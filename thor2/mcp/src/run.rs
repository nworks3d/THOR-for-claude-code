use super::*;

/// Entry point for the `mcp` binary: open the store (never creating one -
/// see `EventStore::open_existing`'s own doc comment: a typo'd path must
/// never quietly produce a brand-new, healthy-looking empty store) and serve
/// stdio, blocking until the client disconnects.
pub fn run(db: &Path, code: Option<CodeIndexPaths>) -> anyhow::Result<()> {
    run_in(db, code, None, None)
}

/// `run`, told which checkout it was started in so the write gate's
/// neighbourhood toll has somewhere to run its checks (see
/// `model::store::declare_in`). `None` means the toll does not exist for
/// this session, exactly like every other check with no anchor to resolve.
pub fn run_in(db: &Path, code: Option<CodeIndexPaths>, root: Option<PathBuf>, worktree: Option<PathBuf>) -> anyhow::Result<()> {
    let store = EventStore::open_existing(db)?;
    let server = match code {
        Some(paths) => ThorMcpServer::with_code_index(store, paths),
        None => ThorMcpServer::new(store),
    }
    // Same sidecar path the CLI derives, from the one place that derives it.
    .with_vectors(serve::semantic_paths::default_vectors_path(db))
    // The everyday lane, in its own file beside the store. Wired on THIS
    // path only - the stdio server, which is the machine that owns its data.
    // The HTTP replica deliberately gets no library: a replica may not append
    // to anything of its own, and unlike remember/revise there is no capture
    // inbox to divert a filing into. There the two tools say plainly that no
    // library is configured, which is the truth, rather than writing a second
    // copy that could never be reconciled.
    .with_library(library::default_path(db));
    // The session this server writes for (K20, K8(c)): Claude Code starts it
    // in the session's own project folder, so that folder's checkout and
    // project are the session's own, and its session id is in the
    // environment. Only for the refusal that names the one fix to run right
    // here, the pending check of a worktree, and which real calls are the
    // writer's own - the trial's root is always the project's REGISTERED
    // working copy, never this folder.
    let session = serve::teeth::SessionCtx {
        own_checkout: worktree.clone().or_else(|| root.clone()),
        own_project: std::env::current_dir().ok().and_then(|cwd| serve::project::resolve_project(&cwd)),
        session_id: std::env::var("CLAUDE_CODE_SESSION_ID").ok().filter(|id| !id.trim().is_empty()),
    };
    let server = server.with_session(session);
    let server = match root {
        Some(root) => server.with_root(root),
        None => server,
    };
    let server = match worktree {
        Some(worktree) => server.with_worktree(worktree),
        None => server,
    };
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async {
        let service = server.serve(rmcp::transport::stdio()).await?;
        service.waiting().await?;
        Ok(())
    })
}

/// True when `bind` can only be reached from this machine. Anything else -
/// including `0.0.0.0`, which is every interface - is a remote surface.
pub(crate) fn is_loopback_bind(bind: &str) -> bool {
    let host = bind.rsplit_once(':').map(|(h, _)| h).unwrap_or(bind).trim_matches(['[', ']']);
    host == "127.0.0.1" || host == "localhost" || host == "::1" || host.starts_with("127.")
}

/// Serve the same tools over Streamable-HTTP, for ONE purpose: a connector
/// that a session away from the main machine can reach.
///
/// WHY THIS REFUSES TO START WITHOUT A CAPTURE INBOX. A machine that is not
/// the authority must never append to its own log - its chain has to stay a
/// pure prefix of the authority's, or the next shipment is refused as a fork
/// and the only way back is rebuilding the replica (see `thor_core::inbox`).
/// 1.0 made divert mode an environment variable, which meant forgetting to
/// set it did not fail: it quietly produced exactly that fork. Here the port
/// simply does not open without somewhere to queue writes, so the dangerous
/// configuration cannot be reached by forgetting something.
///
/// The transport carries no auth of its own. Run it on a LAN or a private
/// tunnel, behind whatever gate the connector already sits behind - the same
/// rule as `ops::transport`, and the same reason.
pub fn run_http(
    db: &Path,
    bind: &str,
    code: Option<CodeIndexPaths>,
    inbox: Option<PathBuf>,
    allowed_hosts: Vec<String>,
) -> anyhow::Result<()> {
    use rmcp::transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    };

    // WHY A REMOTE BIND MUST NAME ITS HOSTS. The transport refuses any
    // request whose `Host` header is not on an allow-list, and that list
    // defaults to loopback only - protection against a browser being tricked
    // into reaching a server that is meant to be local. A connector bound to
    // 0.0.0.0 for a NAS is exactly the case that default does not fit: it
    // came up healthy, logged nothing, and answered every real request with
    // `403 Forbidden: Host header is not allowed`. Deployed and
    // found only by calling it. So the mistake is moved to startup, where it
    // is one line instead of an hour.
    if !is_loopback_bind(bind) && allowed_hosts.is_empty() {
        anyhow::bail!(
            "binding {bind} reaches beyond this machine, so every request will arrive with a Host \
                header this transport refuses by default (403), and nothing in the log will say so. \
                Name the address clients will actually use, e.g. --allowed-host 10.0.0.50 (a bare \
                host matches any port). Bind 127.0.0.1 instead if this was only ever meant to be local."
        );
    }

    let Some(inbox) = inbox else {
        anyhow::bail!(
            "refusing to open an HTTP surface without --capture-inbox. A machine reachable over \
             HTTP is not the authority, and a write applied there forks the log away from the \
             main store: the next ship is refused and the replica has to be rebuilt. Give a file \
             to queue writes into, and drain it from the main machine with `sync drain`."
        );
    };

    let store = EventStore::open_existing(db)?;
    let server = match code {
        Some(paths) => ThorMcpServer::with_code_index(store, paths),
        None => ThorMcpServer::new(store),
    }
    .with_vectors(serve::semantic_paths::default_vectors_path(db))
    .with_capture_inbox(inbox.clone());

    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let service = StreamableHttpService::new(
            move || Ok(server.clone()),
            LocalSessionManager::default().into(),
            {
                // Non-exhaustive upstream, so it is built by mutation rather
                // than by a struct literal: a new field there must never
                // become a compile error here.
                let mut cfg = StreamableHttpServerConfig::default();
                if !allowed_hosts.is_empty() {
                    cfg.allowed_hosts = allowed_hosts.clone();
                }
                cfg
            },
        );
        let app = axum::Router::new().nest_service("/mcp", service);
        let listener = tokio::net::TcpListener::bind(bind).await?;
        let actual = listener.local_addr()?;
        println!("THOR replica connector listening on http://{actual}/mcp");
        println!(
            "writes are QUEUED to {} and applied when the main machine drains them - reads answer \
             from this copy of the store",
            inbox.display()
        );
        axum::serve(listener, app).await?;
        Ok::<(), anyhow::Error>(())
    })
}
