//! The calling side of the workload.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use rand_core::{OsRng, RngCore};
use rdo_core::rns::{call, object, system_clock};
use rdo_core::{Destination, ObjectIdentity, Request, Status};
use rns_transport::destination::link::Link;
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::Transport;
use tokio::sync::Mutex;

use super::{Res, OP_TIMEOUT};

pub fn decode_dest(hex_str: &str) -> Res<Destination> {
    let bytes = hex::decode(hex_str)?;
    bytes.try_into().map_err(|_| "destination must be 16 bytes".into())
}

pub fn random_req_id() -> [u8; 16] {
    let mut id = [0u8; 16];
    OsRng.fill_bytes(&mut id);
    id
}

/// Bounded LRU-style link pool so client outbound Links never accumulate (#859).
pub struct LinkPool {
    pub cap: usize,
    pub entries: VecDeque<(Destination, ObjectIdentity, Arc<Mutex<Link>>)>,
}

impl LinkPool {
    pub fn new(cap: usize) -> Self {
        Self { cap: cap.max(1), entries: VecDeque::new() }
    }

    pub async fn get_or_open(
        &mut self,
        client: &Transport,
        client_id: &PrivateIdentity,
        dest: Destination,
        timeout: Duration,
    ) -> Res<(ObjectIdentity, Arc<Mutex<Link>>)> {
        if let Some(pos) = self.entries.iter().position(|(d, _, _)| *d == dest) {
            let entry = self.entries.remove(pos).ok_or("link pool position missing")?;
            let out = (entry.1, entry.2.clone());
            self.entries.push_back(entry);
            return Ok(out);
        }
        let resolved = object::resolve(client, &dest, timeout).await?;
        let link = object::open_link(client, client_id, &resolved, timeout).await?;
        if self.entries.len() >= self.cap {
            if let Some((_, _, old_link)) = self.entries.pop_front() {
                let _ = client.teardown_link(&old_link).await;
            }
        }
        self.entries.push_back((dest, resolved, link.clone()));
        Ok((resolved, link))
    }

    pub async fn close_all(&mut self, client: &Transport) {
        while let Some((_, _, link)) = self.entries.pop_front() {
            let _ = client.teardown_link(&link).await;
        }
    }
}

pub async fn cold_read_once(
    client: &Transport,
    client_id: &PrivateIdentity,
    dest: Destination,
    timeout: Duration,
) -> Res<()> {
    let resolved = object::resolve(client, &dest, timeout).await?;
    let link = object::open_link(client, client_id, &resolved, timeout).await?;
    let read = read_once(client, &resolved, &link, timeout).await;
    let _ = client.teardown_link(&link).await;
    read
}

/// A READ on a pooled Link, opened first if the pool has none.
pub async fn warm_read_once(
    client: &Transport,
    client_id: &PrivateIdentity,
    pool: &mut LinkPool,
    dest: Destination,
) -> Res<()> {
    let (resolved, link) = pool.get_or_open(client, client_id, dest, OP_TIMEOUT).await?;
    read_once(client, &resolved, &link, OP_TIMEOUT).await
}

async fn read_once(
    client: &Transport,
    object: &ObjectIdentity,
    link: &Arc<Mutex<Link>>,
    timeout: Duration,
) -> Res<()> {
    let req = Request::read(random_req_id(), object.destination(), system_clock() + 60);
    let result = call(client, link, &req, timeout).await?;
    if result.status != Status::Applied {
        return Err(format!("READ status {:?}", result.status).into());
    }
    let value = result.value.as_deref().ok_or("READ returned no value")?;
    if Some(object.verify_revision(value)?.id) != result.version {
        return Err("READ version mismatch".into());
    }
    Ok(())
}
