//! Out-of-band JSON-RPC requests from the ACP agent to the client.
//!
//! `agent-client-protocol` 0.10 predates ACP `elicitation/create`, and its
//! `Client::ext_method` transport always prepends `_` to method names (the ACP
//! extension-method namespace), so it cannot send standard non-underscore
//! methods it does not yet model. Rather than fork or upgrade the crate across
//! a major protocol rewrite, this module inserts a thin framing layer between
//! `AgentSideConnection` and stdio:
//!
//! - All of the crate's outgoing writes are enqueued as whole byte chunks into
//!   one mpsc channel by [`QueueWriter`] (`poll_write` always accepts the whole
//!   slice, and the crate serializes each complete JSON line into a single
//!   `write_all`). [`BridgeParts::write_pump`] is the SOLE writer to the real
//!   stdout and writes bridge request frames through the same channel, so
//!   crate lines and bridge lines can never interleave on stdout.
//! - Bridge request ids are **strings** (`tack-client-rpc-<n>`), while crate
//!   0.10 only generates numeric `RequestId::Number` ids — they can never
//!   collide. [`InterceptReader`] consumes matching response lines before the
//!   crate sees them (so the crate never logs "unknown request id") and
//!   resolves the caller's oneshot.
//! - [`InterceptReader`] also reads the raw `initialize` request line to learn
//!   `clientCapabilities.elicitation.form`, which crate 0.10's typed
//!   `ClientCapabilities` would silently drop as an unknown field.
//!
//! Lifecycle safety: EOF, reader drop, or pump drop closes `pending` under one
//! mutex and drops every sender, so parked requests fail immediately instead
//! of hanging when the client disconnects. Dropping a `request` future (run
//! cancellation) removes its pending entry via a drop guard; any late response
//! carrying our prefix is still swallowed quietly.

use std::collections::HashMap;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll};

use futures_util::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

/// JSON-RPC request id prefix reserved for bridge-issued requests.
const ID_PREFIX: &str = "tack-client-rpc-";
const ID_PREFIX_BYTES: &[u8] = ID_PREFIX.as_bytes();

type PendingSender = oneshot::Sender<Result<Value, Value>>;

#[derive(Default)]
struct PendingState {
    map: HashMap<String, PendingSender>,
    closed: bool,
}

struct Shared {
    pending: Mutex<PendingState>,
    form_elicitation: AtomicBool,
    next_id: AtomicU64,
}

impl Shared {
    fn lock_pending(&self) -> MutexGuard<'_, PendingState> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Mark the bridge closed and drop all parked senders (wakes every waiter).
    fn fail_all(&self) {
        let mut pending = self.lock_pending();
        pending.closed = true;
        pending.map.clear();
    }

    #[cfg(test)]
    fn pending_count(&self) -> usize {
        self.lock_pending().map.len()
    }
}

/// Cloneable, `Send + Sync` handle used by tools to send raw JSON-RPC requests
/// to the ACP client and await their responses.
#[derive(Clone)]
pub struct ClientRpcBridge {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for ClientRpcBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientRpcBridge").finish_non_exhaustive()
    }
}

impl ClientRpcBridge {
    /// Whether the client advertised `clientCapabilities.elicitation.form`.
    /// Populated from the raw `initialize` request before the turn runs.
    pub fn supports_form_elicitation(&self) -> bool {
        self.shared.form_elicitation.load(Ordering::Relaxed)
    }

    /// Send one JSON-RPC request to the client and await its `result` value.
    /// On cancellation of this future, the pending registration is removed.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = format!(
            "tack-client-rpc-{}",
            self.shared.next_id.fetch_add(1, Ordering::Relaxed)
        );
        let (respond, rx) = oneshot::channel();
        {
            let mut pending = self.shared.lock_pending();
            if pending.closed {
                return Err("ACP client connection is closed".to_string());
            }
            pending.map.insert(id.clone(), respond);
        }
        let guard = PendingGuard {
            id: id.clone(),
            shared: self.shared.clone(),
        };

        let mut frame = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|e| e.to_string())?;
        frame.push(b'\n');
        self.tx
            .send(frame)
            .map_err(|_| format!("ACP client connection closed before sending {method}"))?;

        let result = match rx.await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(format!("ACP {method} failed: {error}")),
            Err(_) => Err(format!(
                "ACP connection closed while awaiting response for {method}"
            )),
        };
        drop(guard);
        result
    }
}

struct PendingGuard {
    id: String,
    shared: Arc<Shared>,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.shared.lock_pending().map.remove(&self.id);
    }
}

/// Parts connecting `AgentSideConnection` and stdout to the
/// [`ClientRpcBridge`]. Build once per connection via [`bridge_channel`].
pub struct BridgeParts {
    shared: Arc<Shared>,
    outgoing_rx: mpsc::UnboundedReceiver<Vec<u8>>,
}

impl std::fmt::Debug for BridgeParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgeParts").finish_non_exhaustive()
    }
}

/// Create a connected bridge, the crate-facing `QueueWriter`, and pump parts.
pub fn bridge_channel() -> (ClientRpcBridge, QueueWriter, BridgeParts) {
    let (tx, outgoing_rx) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared {
        pending: Mutex::new(PendingState::default()),
        form_elicitation: AtomicBool::new(false),
        next_id: AtomicU64::new(1),
    });
    let bridge = ClientRpcBridge {
        tx: tx.clone(),
        shared: shared.clone(),
    };
    let writer = QueueWriter { tx };
    let parts = BridgeParts {
        shared,
        outgoing_rx,
    };
    (bridge, writer, parts)
}

impl BridgeParts {
    /// `AsyncRead` handed to `AgentSideConnection`: intercepts bridge response
    /// lines and observes `initialize` capabilities before forwarding bytes.
    pub fn reader<R: AsyncRead + Unpin>(&self, inner: R) -> InterceptReader<R> {
        InterceptReader {
            inner,
            shared: self.shared.clone(),
            inbuf: Vec::new(),
            scan_from: 0,
            out: Vec::new(),
            out_pos: 0,
            eof: false,
        }
    }

    /// Sole writer to the underlying stdout transport. Runs until every
    /// `QueueWriter` and `ClientRpcBridge` sender has been dropped (or a write
    /// error occurs, in which case parked bridge requests are failed when
    /// `self` drops).
    pub async fn write_pump<W: AsyncWrite + Unpin>(mut self, mut inner: W) -> io::Result<()> {
        while let Some(chunk) = self.outgoing_rx.recv().await {
            inner.write_all(&chunk).await?;
            while let Ok(next) = self.outgoing_rx.try_recv() {
                inner.write_all(&next).await?;
            }
            inner.flush().await?;
        }
        inner.close().await?;
        Ok(())
    }
}

impl Drop for BridgeParts {
    fn drop(&mut self) {
        self.shared.fail_all();
    }
}

/// Feeds crate outgoing bytes into the shared FIFO pump queue without ever
/// accepting a partial slice (preserving whole-line atomicity).
#[derive(Clone)]
pub struct QueueWriter {
    tx: mpsc::UnboundedSender<Vec<u8>>,
}

impl std::fmt::Debug for QueueWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueueWriter").finish_non_exhaustive()
    }
}

impl AsyncWrite for QueueWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        match self.tx.send(buf.to_vec()) {
            Ok(()) => Poll::Ready(Ok(buf.len())),
            Err(_) => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "ACP output pump closed",
            ))),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

enum LineAction {
    Forward,
    Swallow,
}

/// Line-delimiting reader in front of `AgentSideConnection`'s stdin stream.
pub struct InterceptReader<R> {
    inner: R,
    shared: Arc<Shared>,
    /// Buffered bytes from the underlying reader not yet forwarded.
    inbuf: Vec<u8>,
    /// Offset in `inbuf` from which to search for the next `\n` (earlier
    /// bytes are already known not to contain one).
    scan_from: usize,
    /// Complete line currently being returned to the crate.
    out: Vec<u8>,
    out_pos: usize,
    eof: bool,
}

impl<R> std::fmt::Debug for InterceptReader<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InterceptReader").finish_non_exhaustive()
    }
}

impl<R> InterceptReader<R> {
    fn inspect_line(&self, line: &[u8]) -> LineAction {
        if contains_subslice(line, ID_PREFIX_BYTES) {
            if let Ok(value) = serde_json::from_slice::<Value>(line) {
                let is_response = value.get("method").is_none();
                if is_response
                    && let Some(id) = value.get("id").and_then(Value::as_str)
                    && id.starts_with(ID_PREFIX)
                {
                    let sender = self.shared.lock_pending().map.remove(id);
                    if let Some(sender) = sender {
                        if let Some(result) = value.get("result") {
                            let _ = sender.send(Ok(result.clone()));
                        } else {
                            let error = value.get("error").cloned().unwrap_or(Value::Null);
                            let _ = sender.send(Err(error));
                        }
                    }
                    // Swallow even late/unmatched responses to our ids so the
                    // crate never logs them as unknown request ids.
                    return LineAction::Swallow;
                }
            }
            return LineAction::Forward;
        }

        if contains_subslice(line, b"initialize")
            && let Ok(value) = serde_json::from_slice::<Value>(line)
            && value.get("method").and_then(Value::as_str) == Some("initialize")
        {
            let form_supported = value
                .pointer("/params/clientCapabilities/elicitation/form")
                .is_some_and(Value::is_object);
            self.shared
                .form_elicitation
                .store(form_supported, Ordering::Relaxed);
        }
        LineAction::Forward
    }
}

impl<R> Drop for InterceptReader<R> {
    fn drop(&mut self) {
        self.shared.fail_all();
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for InterceptReader<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out_buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        if out_buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        loop {
            if self.out_pos < self.out.len() {
                let n = (self.out.len() - self.out_pos).min(out_buf.len());
                out_buf[..n].copy_from_slice(&self.out[self.out_pos..self.out_pos + n]);
                self.out_pos += n;
                return Poll::Ready(Ok(n));
            }

            let scan_start = self.scan_from.min(self.inbuf.len());
            if let Some(rel) = self.inbuf[scan_start..].iter().position(|b| *b == b'\n') {
                let pos = scan_start + rel;
                let line: Vec<u8> = self.inbuf.drain(..=pos).collect();
                self.scan_from = 0;
                if let LineAction::Swallow = self.inspect_line(&line) {
                    continue;
                }
                self.out = line;
                self.out_pos = 0;
                continue;
            }
            self.scan_from = self.inbuf.len();

            if self.eof {
                if self.inbuf.is_empty() {
                    self.shared.fail_all();
                    return Poll::Ready(Ok(0));
                }
                self.out = std::mem::take(&mut self.inbuf);
                self.out_pos = 0;
                self.scan_from = 0;
                continue;
            }

            let mut tmp = [0u8; 8192];
            match Pin::new(&mut self.inner).poll_read(cx, &mut tmp) {
                Poll::Ready(Ok(0)) => {
                    self.eof = true;
                }
                Poll::Ready(Ok(n)) => {
                    self.inbuf.extend_from_slice(&tmp[..n]);
                }
                Poll::Ready(Err(e)) => {
                    self.eof = true;
                    self.shared.fail_all();
                    return Poll::Ready(Err(e));
                }
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use futures_util::io::{AsyncReadExt, AsyncWriteExt};

    /// Immediate in-memory `AsyncRead` with deterministic chunk sizes and EOF.
    struct MemReader {
        data: Vec<u8>,
        pos: usize,
        chunk: usize,
    }

    impl MemReader {
        fn new(text: &str, chunk: usize) -> Self {
            Self {
                data: text.as_bytes().to_vec(),
                pos: 0,
                chunk: chunk.max(1),
            }
        }
    }

    impl AsyncRead for MemReader {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            out: &mut [u8],
        ) -> Poll<io::Result<usize>> {
            if self.pos >= self.data.len() {
                return Poll::Ready(Ok(0));
            }
            let n = (self.data.len() - self.pos).min(self.chunk).min(out.len());
            out[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Poll::Ready(Ok(n))
        }
    }

    /// In-memory writer collecting bytes into a shared buffer.
    #[derive(Clone, Default)]
    struct SharedBufWriter {
        buf: Arc<Mutex<Vec<u8>>>,
        fail_on_write: Arc<AtomicBool>,
    }

    impl SharedBufWriter {
        fn text(&self) -> String {
            String::from_utf8(self.buf.lock().unwrap().clone()).unwrap()
        }
    }

    impl AsyncWrite for SharedBufWriter {
        fn poll_write(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            data: &[u8],
        ) -> Poll<io::Result<usize>> {
            if self.fail_on_write.load(Ordering::Relaxed) {
                return Poll::Ready(Err(io::Error::other("injected write failure")));
            }
            self.buf
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend_from_slice(data);
            Poll::Ready(Ok(data.len()))
        }

        fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    async fn wait_for_lines(writer: &SharedBufWriter, count: usize) -> Vec<Value> {
        for _ in 0..200 {
            let text = writer.text();
            let lines: Vec<&str> = text.lines().collect();
            let ends_clean = text.is_empty() || text.ends_with('\n');
            if lines.len() >= count && ends_clean {
                return lines
                    .iter()
                    .map(|l| serde_json::from_str(l).unwrap())
                    .collect();
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!(
            "timed out waiting for {count} output lines; got: {}",
            writer.text()
        );
    }

    #[tokio::test]
    async fn bridge_roundtrip_intercepts_only_own_responses() {
        let (bridge, crate_writer, parts) = bridge_channel();
        let writer = SharedBufWriter::default();

        let pump_writer = writer.clone();
        let pump = tokio::spawn(parts.write_pump(pump_writer));

        let call_bridge = bridge.clone();
        let call = tokio::spawn(async move {
            call_bridge
                .request(
                    "elicitation/create",
                    json!({"mode": "form", "message": "pick"}),
                )
                .await
        });

        let sent = wait_for_lines(&writer, 1).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["jsonrpc"], "2.0");
        assert_eq!(sent[0]["method"], "elicitation/create");
        assert_eq!(sent[0]["params"]["mode"], "form");
        let id = sent[0]["id"].as_str().unwrap().to_string();
        assert!(id.starts_with(ID_PREFIX));

        // Feed matched response, client lines, and late-unknown bridge-id
        // responses through InterceptReader: only client lines reach crate.
        let line1 = "{\"jsonrpc\":\"2.0\",\"method\":\"session/update\",\"params\":{\"k\":1}}\n"
            .to_string();
        let line2 = "{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"ok\":true}}\n".to_string();
        let bridge_resp = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":\"{id}\",\"result\":{{\"action\":\"accept\"}}}}\n"
        );
        let unknown_resp =
            "{\"jsonrpc\":\"2.0\",\"id\":\"tack-client-rpc-999999\",\"result\":{}}\n".to_string();
        let inbound = format!("{line1}{bridge_resp}{line2}{unknown_resp}");

        // Tiny inner chunks exercise partial-line reassembly in InterceptReader.
        let mut intercepted = InterceptReader {
            inner: MemReader::new(&inbound, 13),
            shared: bridge.shared.clone(),
            inbuf: Vec::new(),
            scan_from: 0,
            out: Vec::new(),
            out_pos: 0,
            eof: false,
        };
        // Read until EOF minus fail_all effect on unrelated lines; oneshot was
        // already resolved during line inspection, so EOF fail_all is harmless.
        let mut forwarded = Vec::new();
        intercepted.read_to_end(&mut forwarded).await.unwrap();
        assert_eq!(forwarded, format!("{line1}{line2}").into_bytes());

        let result = tokio::time::timeout(std::time::Duration::from_secs(1), call)
            .await
            .expect("call task finished")
            .unwrap();
        assert_eq!(result.unwrap(), json!({"action": "accept"}));

        drop(bridge);
        drop(crate_writer);
        tokio::time::timeout(std::time::Duration::from_secs(1), pump)
            .await
            .expect("pump exits once all senders drop")
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn concurrent_crate_writes_and_bridge_requests_do_not_interleave() {
        let (bridge, crate_writer, parts) = bridge_channel();
        let writer = SharedBufWriter::default();
        let pump = tokio::spawn(parts.write_pump(writer.clone()));

        let mut crate_handles = Vec::new();
        for task_id in 0..4 {
            let mut w = crate_writer.clone();
            let cw_line =
                format!("{{\"jsonrpc\":\"2.0\",\"id\":{task_id},\"result\":\"ok-{task_id}\"}}\n");
            crate_handles.push(tokio::spawn(async move {
                for _ in 0..50 {
                    w.write_all(cw_line.as_bytes()).await.unwrap();
                }
            }));
        }
        let mut rpc_handles = Vec::new();
        for i in 0..20 {
            let b = bridge.clone();
            rpc_handles.push(tokio::spawn(async move {
                b.request("elicitation/create", json!({"i": i})).await
            }));
        }
        for h in crate_handles {
            h.await.unwrap();
        }
        for _ in 0..200 {
            if bridge.shared.pending_count() == 20 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        // Cancel every parked bridge request future mid-flight.
        for h in rpc_handles {
            h.abort();
            let _ = h.await;
        }
        assert_eq!(bridge.shared.pending_count(), 0);

        // Bridge frames went through the same FIFO untouched.
        for _ in 0..200 {
            if writer.text().lines().count() >= 220 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let text = writer.text();
        assert!(text.ends_with('\n'), "final line terminated: {text}");
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).expect("every output line is whole JSON"))
            .collect();
        assert_eq!(lines.len(), 220);
        assert_eq!(
            lines.iter().filter(|v| v.get("method").is_some()).count(),
            20
        );
        assert_eq!(
            lines.iter().filter(|v| v.get("result").is_some()).count(),
            200
        );

        drop(crate_writer);
        drop(bridge);
        tokio::time::timeout(std::time::Duration::from_secs(1), pump)
            .await
            .expect("pump finishes cleanly after senders drop")
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn initialize_capability_detected_and_forwarded_verbatim() {
        let raw = "{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"initialize\",\"params\":{\"protocolVersion\":1,\"clientCapabilities\":{\"elicitation\":{\"form\":{}}}}}\n";
        let (bridge, _cw, parts) = bridge_channel();
        assert!(!bridge.supports_form_elicitation());
        let mut reader = parts.reader(MemReader::new(raw, 5));
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        assert_eq!(out, raw.as_bytes());
        assert!(bridge.supports_form_elicitation());

        let raw_no = "{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"initialize\",\"params\":{\"protocolVersion\":1,\"clientCapabilities\":{\"elicitation\":{}}}}\n";
        let (bridge2, _cw2, parts2) = bridge_channel();
        let mut reader2 = parts2.reader(MemReader::new(raw_no, 1024));
        let mut out2 = Vec::new();
        reader2.read_to_end(&mut out2).await.unwrap();
        assert!(!bridge2.supports_form_elicitation());
    }

    #[tokio::test]
    async fn cancellation_drops_pending_and_late_response_is_swallowed() {
        let (bridge, _cw, parts) = bridge_channel();
        let b = bridge.clone();
        let handle = tokio::spawn(async move { b.request("elicitation/create", json!({})).await });
        for _ in 0..100 {
            if bridge.shared.pending_count() == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        assert_eq!(bridge.shared.pending_count(), 1);
        handle.abort();
        let _ = handle.await;
        assert_eq!(bridge.shared.pending_count(), 0);

        let late = "{\"jsonrpc\":\"2.0\",\"id\":\"tack-client-rpc-1\",\"result\":{}}\n";
        let mut reader = parts.reader(MemReader::new(late, 1024));
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        assert!(out.is_empty());
    }

    #[tokio::test]
    async fn reader_drop_and_pump_failure_fail_parked_requests() {
        let (bridge, _cw, parts) = bridge_channel();
        // Hold reader alive (never polled) while request parks; drop fails it.
        let reader = parts.reader(MemReader::new("", 1024));
        let b = bridge.clone();
        let call = tokio::spawn(async move { b.request("elicitation/create", json!({})).await });
        for _ in 0..100 {
            if bridge.shared.pending_count() == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        drop(reader);
        let res = tokio::time::timeout(std::time::Duration::from_secs(1), call)
            .await
            .expect("parked request wakes on reader drop")
            .unwrap();
        assert!(res.is_err());
        // Closed bridge refuses new requests immediately.
        assert!(
            bridge
                .request("elicitation/create", json!({}))
                .await
                .is_err()
        );

        // Pump write error also fails parked requests.
        let (bridge2, _cw2, parts2) = bridge_channel();
        let failing = SharedBufWriter::default();
        failing.fail_on_write.store(true, Ordering::Relaxed);
        let pump2 = tokio::spawn(parts2.write_pump(failing));
        let b2 = bridge2.clone();
        let call2 = tokio::spawn(async move { b2.request("elicitation/create", json!({})).await });
        let res2 = tokio::time::timeout(std::time::Duration::from_secs(1), call2)
            .await
            .expect("parked request wakes on pump failure")
            .unwrap();
        assert!(res2.is_err());
        assert!(pump2.await.unwrap().is_err());
        assert_eq!(bridge2.shared.pending_count(), 0);
    }
}
