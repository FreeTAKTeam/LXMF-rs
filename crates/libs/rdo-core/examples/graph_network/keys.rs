//! A node's directory: `private.json` (0600) with its keys, which never leaves
//! it, and `public.json`, which goes into the manifest.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use rand_core::OsRng;
use rdo_core::{ObjectIdentity, SigningIdentity};
use rns_transport::identity::PrivateIdentity;
use serde::{Deserialize, Serialize};

use crate::manifest::{Id, Key, Member, Persona, Role};
use crate::Res;

const PRIVATE: &str = "private.json";
pub const PUBLIC: &str = "public.json";

#[derive(Serialize, Deserialize)]
struct Stored {
    /// One node key; for the client one per [`Persona`], in order.
    node: Vec<String>,
    /// One key per owned object, in the order of [`Member::items`].
    items: Vec<String>,
}

pub struct Keys {
    pub node: Vec<PrivateIdentity>,
    pub items: Vec<PrivateIdentity>,
}

/// Creates the keys of one node and writes both files.
pub fn create(dir: &Path, name: &str, role: Role, items: usize) -> Res<()> {
    fs::create_dir_all(dir)?;
    let count = if role == Role::Client { Persona::ALL.len() } else { 1 };
    let new = |count| (0..count).map(|_| PrivateIdentity::new_from_rand(OsRng)).collect();
    let keys = Keys { node: new(count), items: new(if role == Role::Twin { items } else { 0 }) };
    let hex = |keys: &[PrivateIdentity]| {
        keys.iter().map(|key| hex::encode(key.to_private_key_bytes())).collect()
    };
    let stored = Stored { node: hex(&keys.node), items: hex(&keys.items) };
    let mut options = OpenOptions::new();
    // Never replaces keys: the IDs in a manifest would lose their objects.
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let path = dir.join(PRIVATE);
    let mut file = options.open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    file.write_all(&serde_json::to_vec(&stored)?)?;
    file.sync_all()?;
    let member = Member {
        name: name.to_owned(),
        role,
        keys: keys.node.iter().map(|key| Key(signer(key).public())).collect(),
        items: keys.items.iter().map(|key| Id(object_id(key))).collect(),
    };
    fs::write(dir.join(PUBLIC), serde_json::to_vec_pretty(&member)?)?;
    Ok(())
}

pub fn load(dir: &Path) -> Res<Keys> {
    let path = dir.join(PRIVATE);
    let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let stored: Stored = serde_json::from_slice(&bytes)?;
    let parse = |keys: Vec<String>| -> Res<Vec<PrivateIdentity>> {
        keys.iter()
            .map(|key| {
                PrivateIdentity::from_private_key_bytes(&hex::decode(key)?)
                    .map_err(|error| format!("{}: {error:?}", path.display()).into())
            })
            .collect()
    };
    Ok(Keys { node: parse(stored.node)?, items: parse(stored.items)? })
}

pub fn signer(key: &PrivateIdentity) -> SigningIdentity {
    SigningIdentity::from_private_bytes(&key.to_private_key_bytes())
}

pub fn object_id(key: &PrivateIdentity) -> rdo_core::Destination {
    ObjectIdentity::new(signer(key).public()).destination()
}
