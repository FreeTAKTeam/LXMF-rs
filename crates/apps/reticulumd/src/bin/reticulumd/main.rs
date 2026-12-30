#![allow(clippy::items_after_test_module)]

mod announce_ingest;
mod announce_persistence;
mod announce_worker;
mod bootstrap;
mod bridge;
mod bridge_helpers;
mod bridge_path_lookup;
mod bridge_rnode_management;
mod bridge_transport_status;
mod bridge_weave_control;
mod configured_interface_runtime;
mod direct_backchannel;
mod discovery_publish;
mod inbound_worker;
mod interface_hot_apply;
mod interfaces;
mod lxmf_destinations;
mod outbound_resources;
mod persistence_metrics;
mod receipt_events;
mod receipt_worker;
mod rpc_loop;
mod systemd_notify;
mod tcp_client_path_table;
#[cfg(test)]
mod tests;
#[cfg(feature = "zmq-pipeline-rpc")]
mod zmq_rpc_loop;

use clap::Parser;
use std::path::PathBuf;

// #709 accounts for requested Rust bytes without imposing an allocation limit.
#[global_allocator]
static GLOBAL_ALLOCATOR: cap::Cap<mimalloc::MiMalloc> =
    cap::Cap::new(mimalloc::MiMalloc, usize::MAX);

const DEFAULT_RPC_UNIX_PATH: &str = "/tmp/lxmf-rpc.sock";

#[derive(Parser, Debug)]
#[command(name = "reticulumd")]
struct Args {
    /// Optional TCP RPC bind address. TCP is opt-in; local Unix RPC is enabled by default.
    #[arg(long)]
    rpc: Option<String>,
    #[arg(long, default_value = "reticulum.db")]
    db: PathBuf,
    /// Historical announce rows to retain, in addition to latest per-peer information.
    #[arg(long, default_value_t = 100_000, value_parser = clap::value_parser!(u64).range(0..=i64::MAX as u64))]
    announce_history_max_rows: u64,
    /// Enable durable ZeroMQ custody; creates a persistent, forward-only storage profile.
    #[arg(long, default_value_t = false)]
    zmq_durable_broker: bool,
    /// Initial total database/WAL budget. Reopening preserves the admitted database budget.
    #[arg(long, default_value_t = 512*1024*1024, value_parser=clap::value_parser!(i64).range(32*1024*1024..), requires="zmq_durable_broker")]
    zmq_broker_budget_bytes: i64,
    /// Declare a consistent daemon backup restore; invalidate old custody receipts.
    #[arg(long, default_value_t = false, requires = "zmq_durable_broker")]
    zmq_broker_restored: bool,
    #[arg(long)]
    config: Option<PathBuf>,
    #[arg(long)]
    identity: Option<PathBuf>,
    #[arg(long, default_value_t = 0)]
    announce_interval_secs: u64,
    #[arg(long)]
    transport: Option<String>,
    #[arg(long, default_value_t = false)]
    strict_interface_startup: bool,
    #[arg(long)]
    rpc_tls_cert: Option<PathBuf>,
    #[arg(long)]
    rpc_tls_key: Option<PathBuf>,
    #[arg(long)]
    rpc_tls_client_ca: Option<PathBuf>,
    #[arg(long)]
    rpc_token_issuer: Option<String>,
    #[arg(long)]
    rpc_token_audience: Option<String>,
    /// Environment variable containing the remote RPC token shared secret.
    #[arg(long)]
    rpc_token_secret_env: Option<String>,
    #[arg(long, default_value_t = 60_000)]
    rpc_token_jti_ttl_ms: u64,
    #[arg(long, default_value_t = 5_000)]
    rpc_token_clock_skew_ms: u64,
    #[arg(long, default_value = DEFAULT_RPC_UNIX_PATH)]
    rpc_unix: Option<PathBuf>,
    #[cfg(feature = "zmq-pipeline-rpc")]
    #[arg(long, value_name = "ENDPOINT")]
    zmq_rpc_endpoint: Option<String>,
    /// Legacy dual-endpoint PUSH/PULL command ingress.
    #[cfg(feature = "zmq-pipeline-rpc")]
    #[arg(long)]
    zmq_rpc_command: Option<String>,
    /// Opt-in local MeshChat HTTP/WebSocket bind address (for example 127.0.0.1:8000).
    #[arg(long)]
    meshchat_bind: Option<std::net::SocketAddr>,
    /// Directory containing the built MeshChat public assets.
    #[arg(long)]
    meshchat_assets: Option<PathBuf>,
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let args = Args::parse();
    let meshchat_bind = args.meshchat_bind;
    let meshchat_assets = args.meshchat_assets.clone();
    let meshchat_state = args.db.with_extension("meshchat.json");
    let meshchat_config = args.config.clone();
    if meshchat_bind.is_some_and(|bind| !bind.ip().is_loopback()) {
        eprintln!("--meshchat-bind must use a loopback address");
        std::process::exit(2);
    }
    #[cfg(unix)]
    if let Some(path) = &args.rpc_unix {
        if let Err(error) = rpc_loop::check_rpc_unix_socket_path_length(path) {
            eprintln!("{error}");
            std::process::exit(2);
        }
    }
    #[cfg(feature = "zmq-pipeline-rpc")]
    let zmq_rpc_command = args.zmq_rpc_command.clone();
    #[cfg(feature = "zmq-pipeline-rpc")]
    let zmq_rpc_endpoint = args.zmq_rpc_endpoint.clone();
    let context = bootstrap::bootstrap(args).await;
    #[cfg(feature = "zmq-pipeline-rpc")]
    {
        run_daemon_loops(
            context,
            zmq_rpc_endpoint,
            zmq_rpc_command,
            meshchat_bind,
            meshchat_assets,
            meshchat_state,
            meshchat_config,
        )
        .await;
    }
    #[cfg(not(feature = "zmq-pipeline-rpc"))]
    {
        let mut receipt_owner = context.receipt_owner;
        let daemon = context.daemon.clone();
        let path_table_persistence = context.path_table_persistence;
        let interface_owner = context.interface_owner;
        let connector_host = context.connector_host;
        spawn_meshchat_api(
            meshchat_bind,
            meshchat_assets,
            meshchat_state,
            meshchat_config,
            context.daemon.clone(),
            connector_host.access(),
        );
        tokio::select! {
            _=rpc_loop::run_rpc_loop(context.rpc_addr, context.daemon, context.rpc_tls, context.rpc_unix)=>{},
            error=async {match receipt_owner.as_mut(){Some(owner)=>owner.wait_failure().await,None=>std::future::pending::<String>().await}}=>log::error!("receipt persistence owner failed; stopping daemon: {error}"),
        }
        systemd_notify::stopping();
        connector_host.shutdown().await;
        if let Some(owner) = &receipt_owner {
            owner.stop_admission();
        }
        let shutdown_daemon = daemon.clone();
        if let Err(error) =
            tokio::task::spawn_blocking(move || shutdown_daemon.shutdown_outbound_workers()).await
        {
            log::error!("outbound shutdown owner failed: {error}");
        }
        announce_persistence::finish_reticulum_path_table_persistence(
            path_table_persistence.clone(),
        )
        .await;
        let mut unclean_interfaces = false;
        if let Some(mut owner) = interface_owner {
            if let Err(error) = owner.shutdown().await {
                log::error!("[daemon] interface owner shutdown failed: {error}");
                unclean_interfaces = true;
            }
        }
        let mut unclean_receipts = false;
        if let Some(owner) = receipt_owner {
            if let Err(error) = owner.drain().await {
                log::error!("unclean receipt shutdown: {error}");
                unclean_receipts = true;
            }
        }
        announce_persistence::finish_packet_hashlist_persistence(path_table_persistence).await;
        if unclean_receipts || unclean_interfaces {
            std::process::exit(1);
        }
    }
}

#[cfg(feature = "zmq-pipeline-rpc")]
async fn run_daemon_loops(
    context: bootstrap::BootstrapContext,
    zmq_rpc_endpoint: Option<String>,
    zmq_rpc_command: Option<String>,
    meshchat_bind: Option<std::net::SocketAddr>,
    meshchat_assets: Option<PathBuf>,
    meshchat_state: PathBuf,
    meshchat_config: Option<PathBuf>,
) {
    let bootstrap::BootstrapContext {
        rpc_addr,
        rpc_unix,
        daemon,
        rpc_tls,
        mut receipt_owner,
        path_table_persistence,
        interface_owner,
        connector_host,
    } = context;
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    spawn_meshchat_api(
        meshchat_bind,
        meshchat_assets,
        meshchat_state,
        meshchat_config,
        daemon.clone(),
        connector_host.access(),
    );
    let signal_shutdown = shutdown_tx.clone();
    let signal_task = tokio::spawn(async move {
        match systemd_notify::shutdown_signal().await {
            Ok(()) => {
                log::info!("[daemon] shutdown signal received");
                signal_shutdown.send_replace(true);
            }
            Err(err) => {
                log::error!("[daemon] failed to install shutdown signal handler: {}", err);
            }
        }
    });

    daemon.configure_zmq_readiness(
        usize::from(zmq_rpc_endpoint.is_some()) + usize::from(zmq_rpc_command.is_some()),
    );
    let mut zmq_owners = Vec::new();
    if let Some(zmq_rpc_endpoint) = zmq_rpc_endpoint {
        let daemon = daemon.clone();
        let shutdown = shutdown_rx.clone();
        zmq_owners.push(tokio::spawn(async move {
            if let Err(err) =
                zmq_rpc_loop::run_zmq_router_loop_until(zmq_rpc_endpoint, true, daemon, shutdown)
                    .await
            {
                log::error!("[daemon] canonical zmq rpc loop stopped: {}", err);
            }
        }));
    }

    if let Some(command_endpoint) = zmq_rpc_command {
        let daemon = daemon.clone();
        let shutdown = shutdown_rx.clone();
        zmq_owners.push(tokio::spawn(async move {
            let config =
                zmq_rpc_loop::ZmqRpcLoopConfig { command_endpoint, require_auth_for_remote: true };
            if let Err(err) = zmq_rpc_loop::run_zmq_rpc_loop_until(config, daemon, shutdown).await {
                log::error!("[daemon] zmq rpc loop stopped: {}", err);
            }
        }));
    }

    tokio::select! {
        _=rpc_loop::run_rpc_loop_until(rpc_addr, daemon.clone(), rpc_tls, rpc_unix, shutdown_rx)=>{},
        error=async {match receipt_owner.as_mut(){Some(owner)=>owner.wait_failure().await,None=>std::future::pending::<String>().await}}=>log::error!("receipt persistence owner failed; stopping daemon: {error}"),
    }
    systemd_notify::stopping();
    shutdown_tx.send_replace(true);
    connector_host.shutdown().await;
    for owner in zmq_owners {
        if let Err(error) = owner.await {
            log::error!("[daemon] ZeroMQ owner failed during shutdown: {error}");
        }
    }
    if let Some(owner) = &receipt_owner {
        owner.stop_admission();
    }
    let shutdown_daemon = daemon.clone();
    if let Err(error) =
        tokio::task::spawn_blocking(move || shutdown_daemon.shutdown_outbound_workers()).await
    {
        log::error!("outbound shutdown owner failed: {error}");
    }
    signal_task.abort();
    if let Err(error) = signal_task.await {
        if !error.is_cancelled() {
            log::error!("[daemon] signal task failed: {error}");
        }
    }
    announce_persistence::finish_reticulum_path_table_persistence(path_table_persistence.clone())
        .await;
    let mut unclean_interfaces = false;
    if let Some(mut owner) = interface_owner {
        if let Err(error) = owner.shutdown().await {
            log::error!("[daemon] interface owner shutdown failed: {error}");
            unclean_interfaces = true;
        }
    }
    let mut unclean_receipts = false;
    if let Some(owner) = receipt_owner {
        if let Err(error) = owner.drain().await {
            log::error!("unclean receipt shutdown: {error}");
            unclean_receipts = true;
        }
    }
    announce_persistence::finish_packet_hashlist_persistence(path_table_persistence).await;
    if unclean_receipts || unclean_interfaces {
        std::process::exit(1);
    }
}

fn spawn_meshchat_api(
    bind: Option<std::net::SocketAddr>,
    assets: Option<PathBuf>,
    state_path: PathBuf,
    config_path: Option<PathBuf>,
    daemon: std::sync::Arc<rns_rpc::RpcDaemon>,
    connectors: impl meshchat_api::connectors::ConnectorAccess + 'static,
) {
    let Some(bind) = bind else {
        return;
    };
    if !bind.ip().is_loopback() {
        log::error!("MeshChat API bind must be loopback until an access policy is configured");
        return;
    }
    // The API lists each announce's aspect: name those announced before aspects were recorded.
    let backfill = daemon.clone();
    tokio::task::spawn_blocking(move || announce_ingest::backfill_announce_aspects(&backfill));
    tokio::spawn(async move {
        let connectors = Some(std::sync::Arc::new(connectors) as _);
        if let Err(err) = meshchat_api::serve_with_connectors(
            bind,
            daemon,
            assets,
            state_path,
            config_path,
            connectors,
        )
        .await
        {
            log::error!("MeshChat API stopped: {err}");
        }
    });
}

#[cfg(test)]
mod broker_budget_tests {
    use super::*;
    #[test]
    fn initial_budget_is_explicit_bounded_and_requires_durable_mode() {
        assert_eq!(
            Args::try_parse_from(["reticulumd"]).unwrap().zmq_broker_budget_bytes,
            512 * 1024 * 1024
        );
        assert_eq!(
            Args::try_parse_from([
                "reticulumd",
                "--zmq-durable-broker",
                "--zmq-broker-budget-bytes",
                "1073741824"
            ])
            .unwrap()
            .zmq_broker_budget_bytes,
            1024 * 1024 * 1024
        );
        assert!(Args::try_parse_from(["reticulumd", "--zmq-broker-budget-bytes", "1073741824"])
            .is_err());
        assert!(Args::try_parse_from([
            "reticulumd",
            "--zmq-durable-broker",
            "--zmq-broker-budget-bytes",
            "1"
        ])
        .is_err());
    }
}
