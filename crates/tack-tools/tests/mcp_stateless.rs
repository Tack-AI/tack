//! MCP `2026-07-28` lifecycle fixture: a server that only speaks the
//! stateless revision rejects `initialize` (upstream's trigger for the
//! `server/discover` retry) and answers the stateless handshake.
//!
//! The client must try `initialize` first, retry with `server/discover` only
//! after a rejection, and never retry transport/auth failures.

#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tack_tools::mcp::{McpClientCallbacks, McpProtocol, McpServerSpec};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone, Copy, Debug)]
enum InitializeAnswer {
    /// A stateless-only server: HTTP 400 with a JSON-RPC error body.
    Http400,
    /// Middleware rejecting the request before MCP sees it: HTTP 400 with a
    /// plain-text body (no JSON-RPC error to parse).
    Http400PlainText,
    /// A transport-level failure (no JSON-RPC answer) that must not be retried.
    Http500PlainText,
}

struct Fixture {
    url: String,
    methods: Arc<Mutex<Vec<String>>>,
}

/// Minimal Streamable HTTP MCP server: JSON responses, one connection per
/// request, no session id (stateless).
async fn serve(answer: InitializeAnswer) -> Fixture {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let methods = Arc::new(Mutex::new(Vec::new()));
    let recorded = methods.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            // Read headers, then the JSON body per content-length.
            let (head_end, _content_length) = loop {
                let Ok(n) = socket.read(&mut chunk).await else {
                    break (None, 0);
                };
                if n == 0 {
                    break (None, 0);
                }
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let length = text[..head_end]
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if buf.len() >= head_end + 4 + length {
                        break (Some(head_end), length);
                    }
                }
            };
            let Some(head_end) = head_end else {
                continue;
            };
            let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
            let body = String::from_utf8_lossy(&buf[head_end + 4..]).to_string();

            // Notification streams (GET) are not needed by this fixture.
            if head.starts_with("GET ") {
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 405 Method Not Allowed\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                    )
                    .await;
                continue;
            }

            let request: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let method = request["method"].as_str().unwrap_or_default().to_string();
            let id = request["id"].clone();
            recorded.lock().unwrap().push(method.clone());

            let (status, payload) = match method.as_str() {
                "initialize" => match answer {
                    InitializeAnswer::Http400 => (
                        "400 Bad Request",
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {
                                "code": -32022,
                                "message": "Unsupported protocol version: use 2026-07-28"
                            }
                        }),
                    ),
                    InitializeAnswer::Http400PlainText => (
                        "400 Bad Request",
                        Value::String("unsupported version".to_string()),
                    ),
                    InitializeAnswer::Http500PlainText => (
                        "500 Internal Server Error",
                        Value::String("backend exploded".to_string()),
                    ),
                },
                "server/discover" => (
                    "200 OK",
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "resultType": "complete",
                            "supportedVersions": ["2026-07-28"],
                            "capabilities": { "tools": {} },
                            "ttlMs": 0,
                            "cacheScope": "private"
                        }
                    }),
                ),
                "tools/list" => (
                    "200 OK",
                    json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": [] } }),
                ),
                // Capability probes for resources/prompts degrade gracefully.
                _ => (
                    "200 OK",
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32601, "message": "method not found" }
                    }),
                ),
            };
            let body = match &payload {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            let content_type = if payload.is_string() {
                "text/plain"
            } else {
                "application/json"
            };
            let response = format!(
                "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    Fixture {
        url: format!("http://{addr}/mcp"),
        methods,
    }
}

fn spec(url: &str) -> McpServerSpec {
    McpServerSpec::http("stateless-fixture".to_string(), url.to_string(), Vec::new())
}

/// Upstream `initializeRejection`/`server/discover` retry: a stateless-only
/// server's HTTP 400 rejection switches the client to the stateless revision.
#[tokio::test]
async fn auto_retries_with_server_discover_after_a_rejected_initialize() {
    let fixture = serve(InitializeAnswer::Http400).await;
    let connection =
        tack_tools::mcp::connect_with(&spec(&fixture.url), McpClientCallbacks::default())
            .await
            .expect("the stateless retry must connect");
    assert!(connection.tools().is_empty());

    let methods = fixture.methods.lock().unwrap().clone();
    assert_eq!(
        methods.first().map(String::as_str),
        Some("initialize"),
        "the legacy handshake must come first: {methods:?}"
    );
    assert_eq!(
        methods.get(1).map(String::as_str),
        Some("server/discover"),
        "the stateless retry must follow the rejection: {methods:?}"
    );
    assert!(
        methods.iter().any(|m| m == "tools/list"),
        "the connected session must list tools: {methods:?}"
    );
}

/// Upstream also retries when a 4xx rejects the request before MCP parses it
/// (a plain-text 400 from middleware): the status alone marks a rejection.
#[tokio::test]
async fn a_plain_text_400_also_retries_with_discover() {
    let fixture = serve(InitializeAnswer::Http400PlainText).await;
    let connection =
        tack_tools::mcp::connect_with(&spec(&fixture.url), McpClientCallbacks::default())
            .await
            .expect("a 4xx rejection must retry with server/discover");
    assert!(connection.tools().is_empty());
    let methods = fixture.methods.lock().unwrap().clone();
    assert_eq!(
        methods.get(1).map(String::as_str),
        Some("server/discover"),
        "{methods:?}"
    );
}

/// `protocol: "2026-07-28"` pins the stateless revision: it skips the legacy
/// handshake even for a server that would answer it.
#[tokio::test]
async fn pinned_stateless_skips_initialize() {
    let fixture = serve(InitializeAnswer::Http400).await;
    let spec = spec(&fixture.url).with_protocol(McpProtocol::Stateless);
    let connection = tack_tools::mcp::connect_with(&spec, McpClientCallbacks::default())
        .await
        .expect("the pinned stateless lifecycle must connect");
    assert!(connection.tools().is_empty());
    let methods = fixture.methods.lock().unwrap().clone();
    assert_eq!(
        methods.first().map(String::as_str),
        Some("server/discover"),
        "{methods:?}"
    );
    assert!(
        !methods.iter().any(|m| m == "initialize"),
        "the pinned lifecycle must not send initialize: {methods:?}"
    );
}

/// A transport/server failure is not a rejection: no `server/discover` probe,
/// and the original error is reported.
#[tokio::test]
async fn transport_failures_do_not_retry_with_discover() {
    let fixture = serve(InitializeAnswer::Http500PlainText).await;
    let error = tack_tools::mcp::connect_with(&spec(&fixture.url), McpClientCallbacks::default())
        .await
        .expect_err("a 500 must not be treated as a stateless rejection");
    assert!(
        error.contains("MCP initialize failed"),
        "unexpected error: {error}"
    );
    let methods = fixture.methods.lock().unwrap().clone();
    assert_eq!(methods, vec!["initialize"], "no stateless retry");
}
