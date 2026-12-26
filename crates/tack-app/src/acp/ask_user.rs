//! ACP `ask_user` handler backed by the standard ACP `elicitation/create`
//! form elicitation method (protocol v1 elicitation spec).
//!
//! Both Zed and JetBrains AI Chat advertise form support via
//! `clientCapabilities.elicitation.form` and render `requestedSchema`
//! primitives natively: `string` + `oneOf` (titled single-select),
//! `array` + `items.anyOf` (titled multi-select), and plain `string`
//! (free-text). One form carries the whole 1–4 question batch; `required`
//! and `minItems: 1` mirror the TUI's non-empty answer requirements.
//!
//! Dismissal (`decline`/`cancel`), incomplete payloads, or client request
//! failures map to `AskUserResponse::Cancelled`, which `AskUserTool` turns
//! into an in-band "decide on your own" result — never a parked agent loop.

use serde_json::{Map, Value, json};
use tack_tools::ask_user::{AskUserHandler, AskUserQuestion, AskUserResponse, answers_from};

use super::client_rpc::ClientRpcBridge;

/// Standard ACP v1 method name (NOT `_`-prefixed like extension methods).
pub const ELICITATION_CREATE_METHOD: &str = "elicitation/create";

/// Interactive `ask_user` handler for ACP sessions on clients that advertise
/// `clientCapabilities.elicitation.form`.
pub struct AcpAskUserHandler {
    bridge: ClientRpcBridge,
    session_id: String,
}

impl std::fmt::Debug for AcpAskUserHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcpAskUserHandler")
            .field("session_id", &self.session_id)
            .finish_non_exhaustive()
    }
}

impl AcpAskUserHandler {
    pub fn new(bridge: ClientRpcBridge, session_id: impl Into<String>) -> Self {
        Self {
            bridge,
            session_id: session_id.into(),
        }
    }
}

#[async_trait::async_trait]
impl AskUserHandler for AcpAskUserHandler {
    async fn ask(&self, questions: Vec<AskUserQuestion>) -> AskUserResponse {
        let params = build_form_params(&self.session_id, &questions);
        match self.bridge.request(ELICITATION_CREATE_METHOD, params).await {
            Ok(result) => parse_elicitation_result(&questions, &result),
            Err(error) => {
                tracing::warn!(
                    session_id = %self.session_id,
                    %error,
                    "ACP ask_user elicitation failed; continuing as cancelled"
                );
                AskUserResponse::Cancelled
            }
        }
    }
}

fn field_key(index: usize) -> String {
    format!("q{}", index + 1)
}

fn question_title(question: &AskUserQuestion) -> String {
    match question.header.as_deref() {
        Some(h) if !h.trim().is_empty() => format!("[{}] {}", h.trim(), question.question),
        _ => question.question.clone(),
    }
}

fn option_schemas(options: &[tack_tools::ask_user::AskUserOption]) -> Vec<Value> {
    options
        .iter()
        .map(|opt| {
            let mut obj = Map::new();
            obj.insert("const".to_string(), Value::String(opt.label.clone()));
            obj.insert("title".to_string(), Value::String(opt.label.clone()));
            if let Some(desc) = opt.description.as_deref()
                && !desc.trim().is_empty()
            {
                obj.insert("description".to_string(), Value::String(desc.to_string()));
            }
            Value::Object(obj)
        })
        .collect()
}

/// Build `elicitation/create` params (`ElicitationFormMode` + `ElicitationSchema`).
fn build_form_params(session_id: &str, questions: &[AskUserQuestion]) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for (i, q) in questions.iter().enumerate() {
        let key = field_key(i);
        let title = question_title(q);
        let prop = if q.multi_select == Some(true) {
            let options = q.options.as_deref().unwrap_or_default();
            json!({
                "type": "array",
                "title": title,
                "minItems": 1,
                "items": { "anyOf": option_schemas(options) },
            })
        } else if let Some(options) = q.options.as_deref().filter(|o| !o.is_empty()) {
            json!({
                "type": "string",
                "title": title,
                "oneOf": option_schemas(options),
            })
        } else {
            json!({
                "type": "string",
                "title": title,
            })
        };
        properties.insert(key.clone(), prop);
        required.push(Value::String(key));
    }

    let message = if questions.len() == 1 {
        "The agent has a question before continuing:".to_string()
    } else {
        format!(
            "The agent has {} questions before continuing:",
            questions.len()
        )
    };
    json!({
        "mode": "form",
        "sessionId": session_id,
        "message": message,
        "requestedSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
        },
    })
}

fn non_blank_str(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

/// Map `CreateElicitationResponse` (`{"action": ..., "content": ...}`) back to
/// the tool's `AskUserResponse`, preserving question order and `Q:`/`A:` pairing.
fn parse_elicitation_result(questions: &[AskUserQuestion], result: &Value) -> AskUserResponse {
    if result.get("action").and_then(Value::as_str) != Some("accept") {
        return AskUserResponse::Cancelled;
    }
    let Some(content) = result.get("content").and_then(Value::as_object) else {
        return AskUserResponse::Cancelled;
    };

    let mut answers = Vec::with_capacity(questions.len());
    for (i, q) in questions.iter().enumerate() {
        let key = field_key(i);
        // JetBrains AI Chat pairs a `<id>_custom` companion text field with a
        // select field when the user supplies custom input. We never emit
        // non-standard companion fields ourselves (other clients would render
        // them as extra text boxes), but tolerate them in responses.
        let custom_key = format!("{key}_custom");
        let custom = non_blank_str(content.get(&custom_key));
        if q.multi_select == Some(true) {
            let mut selected: Vec<String> = content
                .get(&key)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if let Some(custom) = custom
                && !selected.contains(&custom)
            {
                selected.push(custom);
            }
            if selected.is_empty() {
                return AskUserResponse::Cancelled;
            }
            // Same `", "` join as the TUI's MultiSelectDialog.
            answers.push(selected.join(", "));
        } else {
            let value = non_blank_str(content.get(&key)).or(custom);
            let Some(value) = value else {
                return AskUserResponse::Cancelled;
            };
            answers.push(value);
        }
    }

    AskUserResponse::Answered(answers_from(questions, answers))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tack_tools::ask_user::AskUserOption;
    use tokio_util::compat::TokioAsyncReadCompatExt;

    fn option(label: &str, desc: Option<&str>) -> AskUserOption {
        AskUserOption {
            label: label.to_string(),
            description: desc.map(str::to_string),
        }
    }

    fn mixed_questions() -> Vec<AskUserQuestion> {
        vec![
            AskUserQuestion {
                question: "Which approach?".into(),
                header: Some("Approach".into()),
                options: Some(vec![option("A", Some("fast")), option("B", None)]),
                multi_select: None,
            },
            AskUserQuestion {
                question: "Pick features".into(),
                header: None,
                options: Some(vec![option("F1", None), option("F2", None)]),
                multi_select: Some(true),
            },
            AskUserQuestion {
                question: "Any constraints?".into(),
                header: None,
                options: None,
                multi_select: None,
            },
        ]
    }

    #[test]
    fn form_params_shape_is_acp_v1_form() {
        let params = build_form_params("sess-1", &mixed_questions());
        assert_eq!(params["mode"], "form");
        assert_eq!(params["sessionId"], "sess-1");
        assert!(params["message"].is_string());
        assert!(params.get("elicitationId").is_none());
        let schema = &params["requestedSchema"];
        assert_eq!(schema["type"], "object");
        assert_eq!(schema["required"], json!(["q1", "q2", "q3"]));

        let q1 = &schema["properties"]["q1"];
        assert_eq!(q1["type"], "string");
        assert_eq!(q1["title"], "[Approach] Which approach?");
        assert_eq!(
            q1["oneOf"],
            json!([
                {"const": "A", "title": "A", "description": "fast"},
                {"const": "B", "title": "B"},
            ])
        );

        let q2 = &schema["properties"]["q2"];
        assert_eq!(q2["type"], "array");
        assert_eq!(q2["minItems"], 1);
        assert_eq!(
            q2["items"],
            json!({"anyOf": [{"const": "F1", "title": "F1"}, {"const": "F2", "title": "F2"}]})
        );

        let q3 = &schema["properties"]["q3"];
        assert_eq!(q3["type"], "string");
        assert!(q3.get("oneOf").is_none());
    }

    #[test]
    fn accept_maps_all_kinds_and_custom_fallback() {
        let qs = mixed_questions();
        let resp = parse_elicitation_result(
            &qs,
            &json!({
                "action": "accept",
                "content": {
                    "q1": "B",
                    "q2": ["F2", "F1"],
                    "q3": "  keep it simple  ",
                },
            }),
        );
        let AskUserResponse::Answered(answers) = resp else {
            panic!("expected answered");
        };
        assert_eq!(answers.len(), 3);
        assert_eq!(answers[0].question, qs[0].question);
        assert_eq!(answers[0].answer, "B");
        assert_eq!(answers[1].answer, "F2, F1");
        assert_eq!(answers[2].answer, "  keep it simple  ");

        // Custom companion overrides / supplements select values.
        let resp2 = parse_elicitation_result(
            &qs[..2],
            &json!({
                "action": "accept",
                "content": {
                    "q1_custom": "do it my way",
                    "q2": ["F1"],
                    "q2_custom": "F3",
                },
            }),
        );
        let AskUserResponse::Answered(answers2) = resp2 else {
            panic!("expected answered with custom");
        };
        assert_eq!(answers2[0].answer, "do it my way");
        assert_eq!(answers2[1].answer, "F1, F3");
    }

    #[test]
    fn decline_cancel_and_incomplete_payloads_cancel() {
        let qs = mixed_questions();
        for bad in [
            json!({"action": "decline"}),
            json!({"action": "cancel"}),
            json!({"action": "accept"}),
            json!({"action": "accept", "content": null}),
            json!({"action": "accept", "content": {"q1": "A", "q2": ["F1"]}}),
            json!({"action": "accept", "content": {"q1": "A", "q2": [], "q3": "ok"}}),
        ] {
            assert!(
                matches!(
                    parse_elicitation_result(&qs, &bad),
                    AskUserResponse::Cancelled
                ),
                "expected Cancelled for {bad}"
            );
        }
    }

    #[derive(Clone, Default)]
    struct CapturingWriter {
        buf: Arc<Mutex<Vec<u8>>>,
    }

    impl futures_util::io::AsyncWrite for CapturingWriter {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            data: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            self.buf.lock().unwrap().extend_from_slice(data);
            std::task::Poll::Ready(Ok(data.len()))
        }
        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn poll_close(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    /// Runs a real bridge + writer pump + InterceptReader pair over an in-memory
    /// duplex pipe and answers the emitted `elicitation/create` with `reply`.
    async fn run_roundtrip(reply: Value, is_error: bool) -> (AskUserResponse, Value) {
        let (mut client_in, server_in) = tokio::io::duplex(65536);
        let (bridge, _crate_writer, parts) = crate::acp::client_rpc::bridge_channel();
        let reader = parts.reader(server_in.compat());
        let captured = CapturingWriter::default();
        let pump = tokio::spawn(parts.write_pump(captured.clone()));
        let drain = tokio::spawn(async move {
            let mut reader = reader;
            let mut buf = [0u8; 256];
            loop {
                match futures_util::io::AsyncReadExt::read(&mut reader, &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });

        let qs = mixed_questions();
        let handler = AcpAskUserHandler::new(bridge.clone(), "sess-e2e");
        let ask_task = tokio::spawn(async move { handler.ask(qs).await });

        let mut req_line = None;
        for _ in 0..200 {
            let text = String::from_utf8(captured.buf.lock().unwrap().clone()).unwrap();
            if let Some(line) = text.lines().find(|l| l.contains(ELICITATION_CREATE_METHOD)) {
                req_line = Some(line.to_string());
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let req_line = req_line.expect("pump emitted elicitation/create line");
        let req: Value = serde_json::from_str(&req_line).unwrap();
        assert_eq!(req["method"], "elicitation/create");

        let mut envelope = Map::new();
        envelope.insert("jsonrpc".into(), json!("2.0"));
        envelope.insert("id".into(), req["id"].clone());
        if is_error {
            envelope.insert("error".into(), reply);
        } else {
            envelope.insert("result".into(), reply);
        }
        let mut bytes = serde_json::to_vec(&Value::Object(envelope)).unwrap();
        bytes.push(b'\n');
        tokio::io::AsyncWriteExt::write_all(&mut client_in, &bytes)
            .await
            .unwrap();

        let response = tokio::time::timeout(Duration::from_secs(2), ask_task)
            .await
            .expect("ask completed after client reply")
            .unwrap();
        drop(bridge);
        pump.abort();
        drain.abort();
        (response, req["params"].clone())
    }

    #[tokio::test]
    async fn ask_returns_answers_from_elicitation_result() {
        let (resp, params) = run_roundtrip(
            json!({
                "action": "accept",
                "content": {"q1": "B", "q2": ["F1", "F2"], "q3": "low memory"}
            }),
            false,
        )
        .await;
        assert_eq!(params["sessionId"], "sess-e2e");
        let AskUserResponse::Answered(answers) = resp else {
            panic!("expected Answered, got {resp:?}");
        };
        assert_eq!(answers[0].answer, "B");
        assert_eq!(answers[1].answer, "F1, F2");
        assert_eq!(answers[2].answer, "low memory");
    }

    #[tokio::test]
    async fn ask_maps_decline_and_method_not_found_to_cancelled() {
        let (decline, _) = run_roundtrip(json!({"action": "decline"}), false).await;
        assert!(matches!(decline, AskUserResponse::Cancelled));

        let (err, _) =
            run_roundtrip(json!({"code": -32601, "message": "method not found"}), true).await;
        assert!(matches!(err, AskUserResponse::Cancelled));
    }
}
