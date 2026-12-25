//! The fixture Property as an object on real transports, under either binding.

use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use rdo_core::lookup::{announce_app_data, Token};
use rdo_core::rns::{object, open_object_link, register_object, resolve_object};
use rdo_core::{Destination, Owner, PublicIdentity, Revision, SigningIdentity};
use rns_transport::destination::link::Link;
use rns_transport::destination::SingleInputDestination;
use rns_transport::identity::PrivateIdentity;
use rns_transport::transport::Transport;
use serde_json::Value as Json;
use tokio::sync::Mutex;

use super::{binding, fixed, fixtures, fixtures_v2, hex};

pub fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("reserve port");
    listener.local_addr().expect("local addr").port()
}

pub struct NetObject {
    /// Set for the legacy binding v1 only.
    pub token: Option<Token>,
    pub identity: PrivateIdentity,
    pub wanted: Destination,
    pub app_data: Option<Vec<u8>>,
    pub genesis: Revision,
    pub successor: Revision,
}

impl NetObject {
    pub fn v1() -> Self {
        let fixtures = fixtures();
        let token = fixed(hex(&binding(&fixtures, "Property")["token_hex"]));
        Self::new(&fixtures, &fixtures["fixture_identity_private_hex"], Some(token))
    }

    pub fn v2() -> Self {
        let fixtures = fixtures_v2();
        Self::new(&fixtures, &binding(&fixtures, "Property")["identity_private_hex"], None)
    }

    fn new(fixtures: &Json, private: &Json, token: Option<Token>) -> Self {
        let private = hex(private);
        let key = SigningIdentity::from_private_bytes(&fixed(private.clone())).public();
        let revision = |name: &str| {
            Revision::verify(&hex(&fixtures["revisions"][name]["cbor_hex"]), &key).expect(name)
        };
        Self {
            token,
            identity: PrivateIdentity::from_private_key_bytes(&private).expect("owner key"),
            wanted: fixed(hex(&binding(fixtures, "Property")["destination_hex"])),
            app_data: token.map(|token| announce_app_data(&token)),
            genesis: revision("property_genesis"),
            successor: revision("property_successor"),
        }
    }

    pub fn version(&self) -> &'static str {
        if self.token.is_some() {
            "v1"
        } else {
            "v2"
        }
    }

    fn signer(&self) -> SigningIdentity {
        SigningIdentity::from_private_bytes(&self.identity.to_private_key_bytes())
    }

    pub fn key(&self) -> PublicIdentity {
        self.signer().public()
    }

    /// The owner at genesis.
    pub fn owner(&self) -> Owner {
        let history = vec![self.genesis.clone()];
        match self.token {
            Some(_) => Owner::new(self.signer(), history),
            None => Owner::for_object(self.signer(), history),
        }
        .expect("owner")
    }

    pub async fn register(&self, transport: &Transport) -> Arc<Mutex<SingleInputDestination>> {
        match &self.token {
            Some(token) => register_object(transport, &self.identity, token).await,
            None => object::register(transport, &self.identity).await,
        }
    }

    /// Resolves from the Destination alone and checks what came back.
    pub async fn resolve(&self, client: &Transport, timeout: Duration) {
        match &self.token {
            Some(token) => {
                let (binding, _) =
                    resolve_object(client, &self.wanted, timeout).await.expect("resolve v1");
                assert_eq!((binding.owner, &binding.token), (self.key(), token));
            }
            None => {
                let object =
                    object::resolve(client, &self.wanted, timeout).await.expect("resolve v2");
                assert_eq!((object.key(), object.destination()), (self.key(), self.wanted));
            }
        }
    }

    /// Resolves from the Destination alone and opens an identified Link.
    pub async fn connect(
        &self,
        client: &Transport,
        me: &PrivateIdentity,
        timeout: Duration,
    ) -> Arc<Mutex<Link>> {
        self.resolve(client, timeout).await;
        if self.token.is_some() {
            let (_, desc) = resolve_object(client, &self.wanted, timeout).await.expect("cached");
            return open_object_link(client, me, desc, timeout).await.expect("v1 link");
        }
        let object = object::resolve(client, &self.wanted, timeout).await.expect("cached");
        object::open_link(client, me, &object, timeout).await.expect("v2 link")
    }
}
