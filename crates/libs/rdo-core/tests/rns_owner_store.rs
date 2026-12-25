//! `OwnerService` while an object's store waits for its disk.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand_core::OsRng;
use rdo_core::lookup::object_destination;
use rdo_core::revision::ONTOLOGY;
use rdo_core::rns::{
    call, open_object_link, register_object, resolve_object, system_clock, OwnerService,
};
use rdo_core::store::{Chain, Commit, Replay, ReplayKey, StoreResult};
use rdo_core::{
    Destination, MemoryStore, Owner, OwnerStore, Policy, PublicIdentity, Request, Revision,
    SigningIdentity, Status,
};
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{Transport, TransportConfig};

const TIMEOUT: Duration = Duration::from_secs(20);

struct Everyone;

impl Policy for Everyone {
    fn may_read(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
    fn may_propose(&self, _who: &PublicIdentity, _object: &Destination) -> bool {
        true
    }
}

/// A disk that finishes a commit only when the test says so. It gives up after
/// `TIMEOUT`, so that a service blocking its runtime fails and does not hang.
struct SlowStore {
    inner: MemoryStore,
    started: SyncSender<()>,
    finish: Mutex<Receiver<()>>,
}

impl OwnerStore for SlowStore {
    fn create(
        &self,
        object: &Destination,
        key: Option<&PublicIdentity>,
        chain: &[Revision],
    ) -> StoreResult<()> {
        self.inner.create(object, key, chain)
    }
    fn set_key(&self, object: &Destination, key: &PublicIdentity) -> StoreResult<()> {
        self.inner.set_key(object, key)
    }
    fn load(&self, object: &Destination) -> StoreResult<Chain> {
        self.inner.load(object)
    }
    fn set_statement(&self, object: &Destination, statement: Option<&[u8]>) -> StoreResult<()> {
        self.inner.set_statement(object, statement)
    }
    fn replay(&self, key: &ReplayKey, now: u64) -> StoreResult<Option<Replay>> {
        self.inner.replay(key, now)
    }
    fn commit(&self, commit: &Commit<'_>, now: u64) -> StoreResult<()> {
        self.started.send(()).expect("test is running");
        self.finish.lock().expect("finish").recv_timeout(TIMEOUT).expect("commit was released");
        self.inner.commit(commit, now)
    }
}

/// One runtime thread carries both transports and the service: a commit that
/// blocked it would stop everything, other objects included.
#[tokio::test(flavor = "current_thread")]
async fn a_slow_commit_blocks_neither_the_runtime_nor_other_objects() {
    let identity = PrivateIdentity::new_from_rand(OsRng);
    let signer = || SigningIdentity::from_private_bytes(&identity.to_private_key_bytes());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("reserve port");
    let address = listener.local_addr().expect("local addr").to_string();
    drop(listener);
    let server = Arc::new(Transport::new(TransportConfig::new("rdo-owner", &identity, false)));
    let manager = server.iface_manager();
    let tcp = TcpServer::new(address.clone(), manager.clone());
    manager.lock().await.spawn(tcp, TcpServer::spawn);
    let service = Arc::new(OwnerService::new(server.clone(), Arc::new(Everyone), system_clock));
    let (started, commit_started) = sync_channel(1);
    let (release, finish) = sync_channel(1);
    let slow = SlowStore { inner: MemoryStore::default(), started, finish: Mutex::new(finish) };
    let stores: [Arc<dyn OwnerStore>; 2] = [Arc::new(slow), Arc::new(MemoryStore::default())];
    let mut objects = Vec::new();
    for (token, store) in [[1; 16], [2; 16]].iter().zip(stores) {
        let object = object_destination(&signer().public(), token);
        let kind = format!("{ONTOLOGY}Object");
        let genesis = Revision::sign(&signer(), object, None, &kind, BTreeMap::new());
        let chain = vec![genesis.expect("genesis")];
        service.add(Owner::create(signer(), chain, store).expect("owner"));
        register_object(&server, &identity, token).await;
        objects.push(object);
    }
    let runner = service.clone();
    tokio::spawn(async move { runner.run().await });

    let me = PrivateIdentity::new_from_rand(OsRng);
    let client = Transport::new(TransportConfig::new("rdo-client", &me, false));
    client.iface_manager().lock().await.spawn(TcpClient::new(address), TcpClient::spawn);
    let mut links = Vec::new();
    for object in &objects {
        let (_, desc) = resolve_object(&client, object, TIMEOUT).await.expect("resolve");
        links.push(open_object_link(&client, &me, desc, TIMEOUT).await.expect("link"));
    }

    let expires = system_clock() + 60;
    let slow = Request::read([1; 16], objects[0], expires);
    let slow = call(&client, &links[0], &slow, TIMEOUT);
    let fast = async {
        // The slow object's commit is under way before the other one is asked.
        while commit_started.try_recv().is_err() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let fast = Request::read([2; 16], objects[1], expires);
        let fast = tokio::time::timeout(TIMEOUT / 2, call(&client, &links[1], &fast, TIMEOUT));
        let fast = fast.await.expect("the other object answers meanwhile").expect("read");
        release.send(()).expect("release the commit");
        fast
    };
    let (slow, fast) = tokio::join!(slow, fast);
    assert_eq!(fast.status, Status::Applied);
    assert_eq!(slow.expect("read").status, Status::Applied);
}
