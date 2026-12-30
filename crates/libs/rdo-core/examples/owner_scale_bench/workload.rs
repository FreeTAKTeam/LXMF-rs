//! Lookups, reads, one PROPOSE and its replay over loopback TCP. The same for
//! both modes, so that their numbers compare.

use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand_core::OsRng;
use rdo_core::rns::{call, object, system_clock, OwnerService};
use rdo_core::{BoundedOwnerStore, Destination, Request, SqliteStore, Status};
use rns_transport::identity::PrivateIdentity;
use rns_transport::iface::tcp_client::TcpClient;
use rns_transport::iface::tcp_server::TcpServer;
use rns_transport::transport::{Transport, TransportConfig};

use super::client::{cold_read_once, decode_dest, random_req_id, warm_read_once, LinkPool};
use super::report::{live_snapshot, LatencyStats, MemSnapshot, ProposeReplayCheck};
use super::seed::make_body;
use super::{Args, Manifest, Res, OP_TIMEOUT, WARM_LINK_POOL_CAP};

/// The owner node under test.
pub struct Node {
    pub store: Arc<SqliteStore>,
    pub transport: Arc<Transport>,
    pub service: Arc<OwnerService>,
}

#[derive(Default)]
pub struct Outcome {
    pub first_cold_read_ms: Option<f64>,
    pub startup_ready_ms: f64,
    pub snapshots: Vec<MemSnapshot>,
    pub cold_lookup: LatencyStats,
    pub warm_lookup: LatencyStats,
    pub cold_churn: LatencyStats,
    pub propose: LatencyStats,
    pub replay: LatencyStats,
    pub propose_replay_check: Option<ProposeReplayCheck>,
    pub error_samples: Vec<String>,
}

/// `total_start` is when the process began to open its store.
pub async fn run(
    args: &Args,
    manifest: &Manifest,
    node: &Node,
    total_start: Instant,
) -> Res<Outcome> {
    let Node { store, transport: owner_transport, service } = node;
    let long_history_dest = decode_dest(&manifest.long_history_object)?;
    let active_set: Vec<Destination> =
        manifest.active_set.iter().map(|s| decode_dest(s)).collect::<Res<_>>()?;
    let cold_set: Vec<Destination> =
        manifest.cold_set.iter().map(|s| decode_dest(s)).collect::<Res<_>>()?;
    let mut snapshots = Vec::new();
    let mut error_samples = Vec::new();
    let mut push_err = |label: &str, err: String| {
        if error_samples.len() < 16 {
            error_samples.push(format!("{label}: {err}"));
        }
    };
    let mut first_cold_read_ms = None;
    let mut startup_ready_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
    let mut cold_samples = Vec::new();
    let mut cold_errors = 0usize;
    let mut warm_samples = Vec::new();
    let mut warm_errors = 0usize;
    let mut churn_samples = Vec::new();
    let mut churn_errors = 0usize;
    let mut propose_samples = Vec::new();
    let mut propose_errors = 0usize;
    let mut replay_samples = Vec::new();
    let mut replay_errors = 0usize;

    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
    let addr = format!("127.0.0.1:{port}");
    let manager = owner_transport.iface_manager();
    let (server, started) = TcpServer::new(addr.clone(), manager.clone()).with_startup_result();
    manager.lock().await.spawn(server, TcpServer::spawn);
    started.await??;

    let runner = service.clone();
    let service_task = tokio::spawn(async move {
        let _ = runner.run().await;
    });

    let client_id = PrivateIdentity::new_from_rand(OsRng);
    let client_transport =
        Arc::new(Transport::new(TransportConfig::new("scale-client", &client_id, false)));
    client_transport.iface_manager().lock().await.spawn(TcpClient::new(addr), TcpClient::spawn);
    tokio::time::sleep(Duration::from_millis(250)).await;

    // 5a. Cold lookups on a sample from active_set.
    let active_target = args.active_cap.min(active_set.len());
    let cold_active_count = args.lookups.min(active_target);
    let mut touched_active = Vec::with_capacity(cold_active_count);
    for &dest in active_set.iter().take(cold_active_count) {
        let t = Instant::now();
        match cold_read_once(&client_transport, &client_id, dest, OP_TIMEOUT).await {
            Ok(()) => {
                let elapsed = t.elapsed();
                if first_cold_read_ms.is_none() {
                    first_cold_read_ms = Some(elapsed.as_secs_f64() * 1_000.0);
                    startup_ready_ms = total_start.elapsed().as_secs_f64() * 1_000.0;
                }
                cold_samples.push(elapsed);
                touched_active.push(dest);
            }
            Err(err) => {
                cold_errors += 1;
                push_err("cold_lookup", err.to_string());
            }
        }
    }

    // 5b. Warm lookups.
    let mut pool = LinkPool::new(WARM_LINK_POOL_CAP.min(touched_active.len().max(1)));
    if !touched_active.is_empty() {
        for i in 0..args.lookups {
            let dest = touched_active[i % touched_active.len()];
            let t = Instant::now();
            match warm_read_once(&client_transport, &client_id, &mut pool, dest).await {
                Ok(()) => warm_samples.push(t.elapsed()),
                Err(err) => {
                    warm_errors += 1;
                    push_err("warm_lookup", err.to_string());
                }
            }
        }
    }
    pool.close_all(&client_transport).await;
    snapshots.push(live_snapshot("after_warm_set", &args.dir, owner_transport, service)?);

    // 5c. Cold churn on distinct hashes from cold_set.
    let churn_count = args.lookups.min(cold_set.len());
    for &dest in cold_set.iter().take(churn_count) {
        let t = Instant::now();
        match cold_read_once(&client_transport, &client_id, dest, OP_TIMEOUT).await {
            Ok(()) => churn_samples.push(t.elapsed()),
            Err(err) => {
                churn_errors += 1;
                push_err("cold_churn", err.to_string());
            }
        }
    }
    snapshots.push(live_snapshot("after_cold_churn", &args.dir, owner_transport, service)?);

    // 5d. PROPOSE + exact RequestId REPLAY on the long-history object.
    let (revs_before, bytes_before) = stored_object_stats(store, &long_history_dest)?;
    let resolved = object::resolve(&client_transport, &long_history_dest, OP_TIMEOUT).await?;
    let link = object::open_link(&client_transport, &client_id, &resolved, OP_TIMEOUT).await?;
    let read_req = Request::read(random_req_id(), long_history_dest, system_clock() + 60);
    let head_res = call(&client_transport, &link, &read_req, OP_TIMEOUT).await?;
    let head_id = head_res.version.ok_or("long-history READ returned no head version")?;

    let propose_req = Request::propose(
        random_req_id(),
        long_history_dest,
        head_id,
        make_body(999_999, manifest.payload_bytes),
        system_clock() + 120,
    );
    let t = Instant::now();
    let prop_res = call(&client_transport, &link, &propose_req, OP_TIMEOUT).await;
    let propose_elapsed = t.elapsed();
    let prop_res = match prop_res {
        Ok(res) if res.status == Status::Applied => {
            propose_samples.push(propose_elapsed);
            res
        }
        Ok(res) => {
            propose_errors += 1;
            push_err("propose", format!("status {:?}", res.status));
            res
        }
        Err(err) => {
            let _ = client_transport.teardown_link(&link).await;
            return Err(format!("propose failed: {err}").into());
        }
    };
    let prop_bytes = prop_res.value.as_deref().ok_or("PROPOSE returned no value")?;
    let prop_rev = resolved.verify_revision(prop_bytes)?;
    if Some(prop_rev.id) != prop_res.version {
        return Err("PROPOSE version mismatch".into());
    }
    let (revs_after_propose, bytes_after_propose) = stored_object_stats(store, &long_history_dest)?;

    let t = Instant::now();
    let replay_res = call(&client_transport, &link, &propose_req, OP_TIMEOUT).await;
    let replay_elapsed = t.elapsed();
    let replay_res = match replay_res {
        Ok(res) if res.status == Status::Applied => {
            replay_samples.push(replay_elapsed);
            res
        }
        Ok(res) => {
            replay_errors += 1;
            push_err("replay", format!("status {:?}", res.status));
            res
        }
        Err(err) => {
            let _ = client_transport.teardown_link(&link).await;
            return Err(format!("replay failed: {err}").into());
        }
    };
    let (revs_after_replay, bytes_after_replay) = stored_object_stats(store, &long_history_dest)?;
    let exact_replay_match = replay_res.status == prop_res.status
        && replay_res.version == prop_res.version
        && replay_res.value == prop_res.value;
    let duplicate_commits = revs_after_replay.saturating_sub(revs_after_propose);
    if duplicate_commits != 0 || !exact_replay_match {
        replay_errors += 1;
        push_err(
            "replay_verify",
            format!(
                "duplicate_commits={duplicate_commits} exact_replay_match={exact_replay_match}"
            ),
        );
    }

    let propose_replay_check = Some(ProposeReplayCheck {
        object: manifest.long_history_object.clone(),
        revisions_before: revs_before,
        bytes_before,
        revisions_after_propose: revs_after_propose,
        bytes_after_propose,
        revisions_after_replay: revs_after_replay,
        bytes_after_replay,
        duplicate_commits,
        exact_replay_match,
        propose_ms: propose_elapsed.as_secs_f64() * 1_000.0,
        replay_ms: replay_elapsed.as_secs_f64() * 1_000.0,
    });

    let _ = client_transport.teardown_link(&link).await;
    drop(client_transport);
    tokio::time::sleep(Duration::from_millis(200)).await;
    snapshots.push(live_snapshot("after_client_teardown", &args.dir, owner_transport, service)?);
    service_task.abort();

    Ok(Outcome {
        first_cold_read_ms,
        startup_ready_ms,
        snapshots,
        cold_lookup: LatencyStats::from_samples(cold_samples, cold_errors),
        warm_lookup: LatencyStats::from_samples(warm_samples, warm_errors),
        cold_churn: LatencyStats::from_samples(churn_samples, churn_errors),
        propose: LatencyStats::from_samples(propose_samples, propose_errors),
        replay: LatencyStats::from_samples(replay_samples, replay_errors),
        propose_replay_check,
        error_samples,
    })
}

fn stored_object_stats(store: &SqliteStore, dest: &Destination) -> Res<(usize, usize)> {
    let mut from_seq = 0u64;
    let mut total_revs = 0usize;
    let mut total_bytes = 0usize;
    loop {
        let page = store.load_records_page(dest, from_seq, 512)?;
        if page.is_empty() {
            break;
        }
        let len = page.len();
        total_revs += len;
        total_bytes += page.iter().map(|(_, b)| b.len()).sum::<usize>();
        let last_seq = page.last().map(|(seq, _)| *seq).unwrap_or(from_seq);
        if len < 512 {
            break;
        }
        from_seq = last_seq.saturating_add(1);
    }
    Ok((total_revs, total_bytes))
}
