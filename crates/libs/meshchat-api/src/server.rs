use std::net::SocketAddr;

use super::*;

pub async fn serve(
    bind: SocketAddr,
    daemon: Arc<RpcDaemon>,
    assets: Option<PathBuf>,
    state_path: PathBuf,
    config_path: Option<PathBuf>,
) -> std::io::Result<()> {
    serve_with_connectors(bind, daemon, assets, state_path, config_path, None).await
}

pub async fn serve_with_connectors(
    bind: SocketAddr,
    daemon: Arc<RpcDaemon>,
    assets: Option<PathBuf>,
    state_path: PathBuf,
    config_path: Option<PathBuf>,
    connectors: Option<Arc<dyn connectors::ConnectorAccess>>,
) -> std::io::Result<()> {
    if !bind.ip().is_loopback() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "MeshChat API requires a loopback bind",
        ));
    }
    let local = match tokio::fs::read(&state_path).await {
        Ok(bytes) => serde_json::from_slice::<LocalState>(&bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => LocalState::default(),
        Err(error) => return Err(error),
    };
    let (persist_tx, mut persist_rx) =
        mpsc::unbounded_channel::<(LocalState, oneshot::Sender<std::io::Result<()>>)>();
    tokio::spawn(async move {
        while let Some((state, done)) = persist_rx.recv().await {
            let result = persist_state(&state_path, &state).await;
            match done.send(result) {
                Ok(()) => {}
                Err(Ok(())) => log::debug!("[meshchat] state persisted after requester left"),
                Err(Err(error)) => {
                    log::warn!("[meshchat] state persistence failed after requester left: {error}");
                }
            }
        }
    });
    let (events, _) = broadcast::channel(256);
    let state = Arc::new(AppState {
        daemon,
        local: Arc::new(RwLock::new(local)),
        events,
        persist: Some(persist_tx),
        config: config_path.map(|path| Arc::new(interface_control::ConfigStore::new(path))),
        connectors,
    });
    if let Some(value) = state
        .local
        .read()
        .await
        .config
        .get("lxmf_preferred_propagation_node_destination_hash")
        .cloned()
    {
        let peer = control::preferred_propagation_node(&value)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.1))?;
        state
            .rpc("set_outbound_propagation_node", Some(json!({"peer":peer})))
            .await
            .map_err(|error| std::io::Error::other(error.1))?;
    }
    let listener = tokio::net::TcpListener::bind(bind).await?;
    let local_addr = listener.local_addr()?;
    log::info!("MeshChat API listening on http://{local_addr}");
    let policy = request_policy::RequestPolicy::for_bind(local_addr);
    axum::serve(listener, build_router(state, assets, policy)).await
}

async fn persist_state(path: &std::path::Path, state: &LocalState) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(state).map_err(std::io::Error::other)?;
    let temp = path.with_extension("meshchat.tmp");
    tokio::fs::write(&temp, bytes).await?;
    tokio::fs::rename(temp, path).await
}
