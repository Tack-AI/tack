#![allow(unsafe_code)]
//! End-to-end ACP `ask_user` tests: drive the production `connect_with_bridge`
//! wiring over an in-memory duplex pipe with a RAW JSON-RPC client (not crate
//! 0.10's `ClientSideConnection`, which cannot deserialize non-`_` methods like
//! `elicitation/create`). Verifies real wire frames, capability gating, and
//! tool-result delivery back into the agent loop.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tack_ai::{
    AssistantMessage, ContentBlock as TackContentBlock, Context, Model, ModelCost, Provider,
    StopReason as TackStopReason, StreamOptions, event_stream,
};
use tack_app::acp::agent::TackAcpAgent;
use tack_app::acp::{SharedConn, connect_with_bridge};
use tack_app::settings::Settings;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

#[derive(Debug)]
struct ScriptedProvider {
    scripts: Mutex<Vec<AssistantMessage>>,
}

impl Provider for ScriptedProvider {
    fn stream(
        &self,
        model: &Model,
        _context: &Context,
        _options: StreamOptions,
    ) -> tack_ai::AssistantMessageEventStream {
        let (sender, stream) = event_stream();
        let message = {
            let mut scripts = self.scripts.lock().unwrap();
            if scripts.is_empty() {
                let mut m = AssistantMessage::pending(model);
                m.stop_reason = TackStopReason::Error;
                m.error_message = Some("no script left".into());
                m
            } else {
                scripts.remove(0)
            }
        };
        tokio::spawn(async move {
            let _ = sender.push(tack_ai::AssistantMessageEvent::Start {
                partial: message.clone(),
            });
            match message.stop_reason {
                TackStopReason::Error | TackStopReason::Aborted => {
                    sender.finish(tack_ai::AssistantMessageEvent::Error {
                        reason: message.stop_reason,
                        error: message,
                    });
                }
                reason => sender.finish(tack_ai::AssistantMessageEvent::Done { reason, message }),
            }
        });
        stream
    }
}

fn test_model() -> Model {
    Model {
        rank: None,
        label: None,
        id: "mock".into(),
        name: "Mock".into(),
        api: "anthropic-messages".into(),
        provider: "anthropic".into(),
        base_url: "http://localhost".into(),
        reasoning: false,
        thinking_level_map: None,
        input: vec![tack_ai::InputKind::Text],
        cost: ModelCost::default(),
        context_window: 200_000,
        max_tokens: 4096,
        sampling_params: None,
        headers: None,
        compat: None,
    }
}

fn assistant_text(text: &str) -> AssistantMessage {
    let mut m = AssistantMessage::pending(&test_model());
    m.stop_reason = TackStopReason::Stop;
    m.content = vec![TackContentBlock::text(text)];
    m
}

fn assistant_ask_user() -> AssistantMessage {
    let mut m = AssistantMessage::pending(&test_model());
    m.stop_reason = TackStopReason::ToolUse;
    m.content = vec![TackContentBlock::ToolCall {
        id: "tc-ask-1".into(),
        name: "ask_user".into(),
        arguments: json!({
            "questions": [
                {
                    "question": "Pick one",
                    "header": "Choice",
                    "options": [
                        {"label": "A", "description": "first"},
                        {"label": "B"}
                    ]
                },
                {"question": "Why?"}
            ]
        }),
        arguments_error: None,
        thought_signature: None,
        namespace: None,
    }];
    m
}

fn test_agent_dir() -> &'static PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        std::mem::forget(dir);
        unsafe { std::env::set_var("TACK_AGENT_DIR", &path) };
        path
    })
}

struct RawClient {
    lines: Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
    writer: tokio::io::WriteHalf<tokio::io::DuplexStream>,
    next_id: i64,
    updates: Vec<Value>,
    elicitations: Vec<Value>,
}

impl RawClient {
    async fn send_request(&mut self, method: &str, params: Value) -> i64 {
        self.next_id += 1;
        let id = self.next_id;
        self.send_line(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .await;
        id
    }

    async fn send_line(&mut self, value: Value) {
        let mut bytes = serde_json::to_vec(&value).unwrap();
        bytes.push(b'\n');
        self.writer.write_all(&bytes).await.unwrap();
        self.writer.flush().await.unwrap();
    }

    async fn read_message(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(15), self.lines.next_line())
            .await
            .expect("timed out waiting for server line")
            .expect("stdin read error")
            .expect("server closed stdout early");
        serde_json::from_str(&line)
            .unwrap_or_else(|e| panic!("server emitted non-JSON line ({e}): {line}"))
    }

    /// Drive messages until the response to `id` arrives, answering client-side
    /// requests (permission prompts and `elicitation/create`) on the way.
    async fn await_response(&mut self, id: i64, ask_answer: &Value) -> Value {
        loop {
            let msg = self.read_message().await;
            if msg.get("method").is_some() && msg.get("id").is_none_or(Value::is_null) {
                // Notification (e.g. session/update): no response expected.
                self.updates.push(msg);
                continue;
            }
            if msg.get("method").is_some() {
                let method = msg["method"].as_str().unwrap();
                let req_id = msg["id"].clone();
                if method == "elicitation/create" {
                    self.elicitations.push(msg["params"].clone());
                    self.send_line(json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": ask_answer,
                    }))
                    .await;
                } else if method == "session/request_permission" {
                    let options = msg["params"]["options"].as_array().unwrap();
                    let chosen = options
                        .iter()
                        .find(|o| o["kind"] == "allow_once")
                        .unwrap_or(&options[0]);
                    self.send_line(json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "outcome": {
                                "outcome": "selected",
                                "optionId": chosen["optionId"],
                            }
                        },
                    }))
                    .await;
                } else {
                    self.send_line(json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": {"code": -32601, "message": format!("unexpected {method}")},
                    }))
                    .await;
                }
                continue;
            }
            if msg["id"] == json!(id) {
                assert!(
                    msg.get("error").is_none(),
                    "server returned JSON-RPC error: {msg}"
                );
                return msg["result"].clone();
            }
            panic!("unexpected response frame: {msg}");
        }
    }

    /// Drain trailing `session/update` notifications emitted by spawned local
    /// tasks that can land just after the `session/prompt` response (idle-bound).
    async fn drain_updates(&mut self) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            let idle = Duration::from_millis(100).min(remaining);
            match tokio::time::timeout(idle, self.lines.next_line()).await {
                Ok(Ok(Some(line))) => {
                    if let Ok(msg) = serde_json::from_str::<Value>(&line)
                        && msg.get("method").is_some()
                        && msg.get("id").is_none_or(Value::is_null)
                    {
                        self.updates.push(msg);
                    }
                }
                _ => break,
            }
        }
    }
}

fn collect_texts(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(text) = map.get("text").and_then(Value::as_str) {
                out.push(text.to_string());
            }
            for v in map.values() {
                collect_texts(v, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_texts(item, out);
            }
        }
        _ => {}
    }
}

struct TurnOutcome {
    elicitations: Vec<Value>,
    stop_reason: String,
    tool_texts: Vec<String>,
}

async fn run_ask_user_turn(form_capable: bool, ask_answer: Value) -> TurnOutcome {
    test_agent_dir();
    let scripts = vec![
        assistant_ask_user(),
        assistant_text("finished after answers"),
    ];
    let provider = Arc::new(ScriptedProvider {
        scripts: Mutex::new(scripts),
    });
    let cwd_dir = tempfile::tempdir().unwrap();

    let (agent_end, client_end) = tokio::io::duplex(4 << 20);
    let (agent_read, agent_write) = tokio::io::split(agent_end);
    let (client_read, client_write) = tokio::io::split(client_end);

    let shared: SharedConn = Rc::new(RefCell::new(None));
    let mut settings = Settings::default();
    settings.features.shell_hooks = false;
    let agent = TackAcpAgent::with_dependencies(
        shared.clone(),
        test_model(),
        provider,
        Arc::new(tack_ai::oauth::StaticAuth::from(Some("test-key".into()))),
        settings,
        None,
    );
    let (agent_conn, io_task, pump_task) =
        connect_with_bridge(agent, agent_write.compat_write(), agent_read.compat());
    shared.borrow_mut().replace(Rc::new(agent_conn));
    let io_handle = tokio::task::spawn_local(io_task);

    let mut client = RawClient {
        lines: BufReader::new(client_read).lines(),
        writer: client_write,
        next_id: 0,
        updates: Vec::new(),
        elicitations: Vec::new(),
    };

    let mut client_caps = json!({"terminal": false});
    if form_capable {
        client_caps["elicitation"] = json!({"form": {}});
    }
    let init_id = client
        .send_request(
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": client_caps}),
        )
        .await;
    let init = client.await_response(init_id, &ask_answer).await;
    assert_eq!(init["protocolVersion"], 1);

    let new_id = client
        .send_request(
            "session/new",
            json!({"cwd": cwd_dir.path(), "mcpServers": []}),
        )
        .await;
    let new_res = client.await_response(new_id, &ask_answer).await;
    let session_id = new_res["sessionId"].as_str().unwrap().to_string();

    let prompt_id = client
        .send_request(
            "session/prompt",
            json!({
                "sessionId": session_id,
                "prompt": [{"type": "text", "text": "ask me a question first"}],
            }),
        )
        .await;
    let prompt_res = client.await_response(prompt_id, &ask_answer).await;
    let stop_reason = prompt_res["stopReason"].as_str().unwrap().to_string();
    client.drain_updates().await;

    let mut texts = Vec::new();
    for u in &client.updates {
        collect_texts(u, &mut texts);
    }
    for e in &client.elicitations {
        assert_eq!(e["sessionId"], json!(session_id));
    }

    // Tear down the connection cleanly (close client writer, drain server).
    drop(client.writer);
    drop(client.lines);
    let _ = tokio::time::timeout(Duration::from_secs(5), io_handle).await;
    pump_task.abort();
    let _ = cwd_dir;

    TurnOutcome {
        elicitations: client.elicitations,
        stop_reason,
        tool_texts: texts,
    }
}

#[tokio::test(flavor = "current_thread")]
async fn acp_ask_user_elicits_form_from_capable_client_and_continues() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let outcome = run_ask_user_turn(
                true,
                json!({"action": "accept", "content": {"q1": "B", "q2": "because tests"}}),
            )
            .await;
            assert_eq!(outcome.stop_reason, "end_turn");
            assert_eq!(
                outcome.elicitations.len(),
                1,
                "expected exactly one elicitation/create"
            );
            let params = &outcome.elicitations[0];
            assert_eq!(params["mode"], "form");
            assert_eq!(params["requestedSchema"]["required"], json!(["q1", "q2"]));
            assert_eq!(
                params["requestedSchema"]["properties"]["q1"]["type"],
                "string"
            );
            let joined = outcome.tool_texts.join("\n");
            assert!(joined.contains("A: B"), "expected answer A in: {joined}");
            assert!(
                joined.contains("A: because tests"),
                "expected free-text answer in: {joined}"
            );
            assert!(
                !joined.contains("ask_user is unavailable"),
                "must not return headless unavailable text: {joined}"
            );
        })
        .await;
}

#[tokio::test(flavor = "current_thread")]
async fn acp_ask_user_without_form_capability_degrades_without_request() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let outcome = run_ask_user_turn(false, Value::Null).await;
            assert_eq!(outcome.stop_reason, "end_turn");
            assert!(
                outcome.elicitations.is_empty(),
                "non-capable client must never receive elicitation/create"
            );
            let joined = outcome.tool_texts.join("\n");
            assert!(
                joined.contains("ask_user is unavailable in this mode"),
                "expected graceful in-band fallback in: {joined}"
            );
        })
        .await;
}
