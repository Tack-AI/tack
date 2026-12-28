//! Wire-payload coverage for GoogleCompat, shared by Gemini and Vertex.
#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use tack_ai::{
    AssistantMessage, ContentBlock, Context, InputContentBlock, InputKind, Message, Model,
    ModelCost, StopReason, StreamOptions, ThinkingBudgets, ThinkingLevel, ToolResultMessage,
    provider_for,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

const GOOGLE_SUCCESS: &str = include_str!("fixtures/google_success.sse");

async fn serve_once() -> (String, tokio::sync::oneshot::Receiver<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 8192];
        let request = loop {
            let count = socket.read(&mut chunk).await.unwrap();
            assert!(count > 0, "request ended before its body");
            bytes.extend_from_slice(&chunk[..count]);
            let request = String::from_utf8_lossy(&bytes).into_owned();
            if let Some(head_end) = request.find("\r\n\r\n") {
                let content_length = request[..head_end]
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if request.len() - head_end - 4 >= content_length {
                    break request;
                }
            }
        };
        let head_end = request.find("\r\n\r\n").unwrap();
        let path = request.lines().next().unwrap_or_default().to_string();
        let body = serde_json::from_str(&request[head_end + 4..]).unwrap();
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{GOOGLE_SUCCESS}",
            GOOGLE_SUCCESS.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
        let _ = tx.send((path, body));
    });
    (format!("http://{address}"), rx)
}

fn model(api: &str, provider: &str, base_url: &str, id: &str, compat: Value) -> Model {
    Model {
        rank: None,
        label: None,
        id: id.to_string(),
        name: id.to_string(),
        api: api.to_string(),
        provider: provider.to_string(),
        base_url: base_url.to_string(),
        reasoning: true,
        thinking_level_map: None,
        input: vec![InputKind::Text],
        cost: ModelCost::default(),
        context_window: 128_000,
        max_tokens: 4096,
        sampling_params: None,
        headers: None,
        compat: Some(compat),
    }
}

fn context(model: &Model) -> Context {
    let mut assistant = AssistantMessage::pending(model);
    assistant.stop_reason = StopReason::ToolUse;
    assistant.content = vec![ContentBlock::ToolCall {
        id: "call:1".to_string(),
        name: "read".to_string(),
        arguments: json!({ "path": "a.rs" }),
        arguments_error: None,
        thought_signature: None,
        namespace: None,
    }];
    Context {
        messages: vec![
            Message::user("read a file"),
            Message::Assistant(assistant),
            Message::ToolResult(ToolResultMessage {
                tool_call_id: "call:1".to_string(),
                tool_name: "read".to_string(),
                content: vec![InputContentBlock::text("done")],
                details: None,
                usage: None,
                is_error: false,
                timestamp: 1,
            }),
        ],
        ..Default::default()
    }
}

#[tokio::test]
async fn gemini_and_vertex_payloads_honor_explicit_google_compat() {
    let cases = [
        (
            "gemini-helium",
            json!({ "thinkingConfig": "level", "requiresToolCallId": true }),
            ThinkingLevel::Minimal,
            json!({ "includeThoughts": true, "thinkingLevel": "MINIMAL" }),
            true,
        ),
        (
            "gemini-4-argon",
            json!({ "thinkingConfig": "budget", "requiresToolCallId": false }),
            ThinkingLevel::High,
            json!({ "includeThoughts": true, "thinkingBudget": 1234 }),
            false,
        ),
    ];

    for (api, provider_name) in [
        ("google-generative-ai", "google"),
        ("google-vertex", "google-vertex"),
    ] {
        for (id, compat, reasoning, expected_thinking, expects_id) in &cases {
            let (base_url, request) = serve_once().await;
            let model = model(api, provider_name, &base_url, id, compat.clone());
            let result = provider_for(&model)
                .unwrap()
                .complete(
                    &model,
                    &context(&model),
                    StreamOptions {
                        api_key: Some("test-key".to_string()),
                        reasoning: Some(*reasoning),
                        thinking_budgets: Some(ThinkingBudgets {
                            minimal: 1,
                            low: 2,
                            medium: 3,
                            high: 1234,
                        }),
                        ..Default::default()
                    },
                )
                .await;
            assert_eq!(result.stop_reason, StopReason::Stop, "{api}/{id}");
            let (path, payload) = request.await.unwrap();
            assert!(path.contains(":streamGenerateContent"), "{path}");
            assert_eq!(payload["thinkingConfig"], *expected_thinking, "{api}/{id}");
            if *expects_id {
                assert_eq!(payload["thinkingConfig"].get("thinkingBudget"), None);
            } else {
                assert_eq!(payload["thinkingConfig"].get("thinkingLevel"), None);
            }

            let call = &payload["contents"][1]["parts"][0]["functionCall"];
            let response = &payload["contents"][2]["parts"][0]["functionResponse"];
            if *expects_id {
                // ID inference used to omit this unversioned model's IDs;
                // explicit compat includes them in both directions.
                assert_eq!(call["id"], json!("call:1"), "{api}/{id}");
                assert_eq!(response["id"], json!("call:1"), "{api}/{id}");
            } else {
                assert!(call.get("id").is_none(), "{api}/{id}: {call}");
                assert!(response.get("id").is_none(), "{api}/{id}: {response}");
            }
        }
    }
}
