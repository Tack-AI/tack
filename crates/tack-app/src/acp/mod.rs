//! ACP (Agent Client Protocol) server mode: `tack acp`.
//!
//! Uses the official `agent-client-protocol` 0.x crate (JSON-RPC 2.0 over
//! stdio). The crate's futures are `?Send`, so everything ACP-side runs on a
//! current-thread runtime inside a `LocalSet`; the agent loop and tools are
//! `Send` and run via `tokio::spawn` on the same runtime.
//!
//! Known v1 SDK wart: handlers don't receive the connection, so a clone-able
//! handle is stashed in shared state (`Rc<RefCell<Option<AgentSideConnection>>>`)
//! right after construction.

pub mod agent;
pub mod ask_user;
pub mod client_rpc;
pub mod convert;
pub mod session;
pub mod terminal;

use std::cell::RefCell;
use std::rc::Rc;

use agent_client_protocol::AgentSideConnection;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

use self::agent::TackAcpAgent;

/// Shared handle through which handlers reach the client connection.
/// `AgentSideConnection` is not `Clone`, so it lives behind an `Rc`.
pub type SharedConn = Rc<RefCell<Option<Rc<AgentSideConnection>>>>;

/// Build an `AgentSideConnection` over `outgoing`/`incoming` with the raw
/// client-RPC bridge wired in (for `elicitation/create`, which the pinned
/// `agent-client-protocol` crate does not model).
///
/// Returns `(conn, io_task, pump_task)`:
/// - store `conn` into `SharedConn` so handlers can reach standard client calls;
/// - drive `io_task` to completion to serve the connection;
/// - abort `pump_task` once `io_task` finishes so teardown never blocks on stdout.
///
/// Shared by `serve()` (stdio) and integration tests (in-memory duplex) so
/// tests exercise the exact production framing, not a parallel wiring.
pub fn connect_with_bridge<R, W>(
    mut agent: TackAcpAgent,
    outgoing: W,
    incoming: R,
) -> (
    AgentSideConnection,
    impl std::future::Future<Output = agent_client_protocol::Result<()>>,
    tokio::task::JoinHandle<()>,
)
where
    R: futures_util::io::AsyncRead + Unpin + 'static,
    W: futures_util::io::AsyncWrite + Unpin + 'static,
{
    let (bridge, crate_writer, parts) = client_rpc::bridge_channel();
    agent.set_client_rpc_bridge(bridge);
    let crate_reader = parts.reader(incoming);
    let (conn, io_task) = AgentSideConnection::new(agent, crate_writer, crate_reader, |fut| {
        tokio::task::spawn_local(fut);
    });
    let pump_task = tokio::task::spawn_local(async move {
        if let Err(error) = parts.write_pump(outgoing).await {
            tracing::debug!(%error, "ACP stdout pump stopped");
        }
    });
    (conn, io_task, pump_task)
}

/// Run the ACP server on stdin/stdout until the client disconnects.
pub async fn serve(overrides: &agent::AcpOverrides) -> anyhow::Result<()> {
    let shared_conn: SharedConn = Rc::new(RefCell::new(None));
    let agent = TackAcpAgent::new(shared_conn.clone(), overrides)?;
    // Kept alive past the connection so session plugins can be shut down
    // once the client disconnects (graceful stop + final metrics drain).
    let sessions = agent.sessions();

    let local = tokio::task::LocalSet::new();
    let result = local
        .run_until(async move {
            let stdout = tokio::io::stdout().compat_write();
            let stdin = tokio::io::stdin().compat();
            let (conn, io_task, pump_task) = connect_with_bridge(agent, stdout, stdin);
            shared_conn.borrow_mut().replace(Rc::new(conn));

            let result = io_task
                .await
                .map_err(|e| anyhow::anyhow!("ACP connection error: {e}"));
            pump_task.abort();
            result
        })
        .await;

    // The connection ended (client disconnect or io error). ACP has no
    // session/close handshake, so this is the only teardown point for the
    // per-session ExtensionManagers; without it every session's plugins
    // (processes/connections) and their final metrics flush leaked until
    // process exit. Runs inside the LocalSet: plugin shutdown may
    // spawn_local.
    local
        .run_until(session::shutdown_all_sessions(&sessions))
        .await;
    result
}
