//! Anthropic strict-prefer fallback against real HTTP/SSE payloads.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tack_ai::constrained_sampling::ConstrainedSampling;
use tack_ai::retry::{RetryPolicy, RetryingProvider, is_retryable_assistant_error};
use tack_ai::{
    Context, InputKind, Message, Model, ModelCost, Provider, StopReason, StreamOptions,
    ToolDefinition, cleanup_session_resources, provider_for,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const SUCCESS: &str = include_str!("fixtures/anthropic_messages_success.sse");
const SCHEMA_FAILED: &str = include_str!("fixtures/anthropic_schema_enforcement_failed.sse");
const GRAMMAR_ERROR: &str = "The compiled grammar is too large, which would cause performance issues. Simplify your tool schemas or reduce the number of strict tools.";

async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let count = socket.read(&mut chunk).await.unwrap();
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        let request = String::from_utf8_lossy(&bytes);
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
                return request[head_end + 4..].to_string();
            }
        }
    }
    String::new()
}

fn response(status: &str, body: &str) -> (String, String) {
    (status.to_string(), body.to_string())
}

fn error_response(message: &str, error_type: &str) -> (String, String) {
    response(
        "400 Bad Request",
        &json!({
            "type": "error",
            "error": { "type": error_type, "message": message }
        })
        .to_string(),
    )
}

async fn serve_sequence(
    responses: Vec<(String, String)>,
) -> (String, Arc<Mutex<Vec<Value>>>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let payloads = Arc::new(Mutex::new(Vec::new()));
    let server_payloads = payloads.clone();
    let handle = tokio::spawn(async move {
        for (status, body) in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_request(&mut socket).await;
            server_payloads
                .lock()
                .unwrap()
                .push(serde_json::from_str(&request).unwrap());
            let response = format!(
                "HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (format!("http://{address}"), payloads, handle)
}

fn model(base_url: &str) -> Model {
    Model {
        rank: None,
        label: None,
        id: "claude-test".to_string(),
        name: "Claude Test".to_string(),
        api: "anthropic-messages".to_string(),
        provider: "anthropic".to_string(),
        base_url: base_url.to_string(),
        reasoning: false,
        thinking_level_map: None,
        input: vec![InputKind::Text],
        cost: ModelCost::default(),
        context_window: 200_000,
        max_tokens: 100,
        sampling_params: None,
        headers: None,
        compat: Some(json!({ "supportsStrictTools": true })),
    }
}

fn tool(name: &str, strict: Option<&str>) -> ToolDefinition {
    ToolDefinition {
        name: name.to_string(),
        description: "Look up a value".to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "value": { "type": "string" },
                "optional": { "type": "number" }
            },
            "required": ["value"]
        }),
        defer_loading: false,
        constrained_sampling: strict.map(|strict| ConstrainedSampling::JsonSchema {
            strict: Some(strict.to_string()),
        }),
    }
}

fn context(tools: Vec<ToolDefinition>) -> Context {
    Context {
        messages: vec![Message::user("Hello")],
        tools,
        ..Default::default()
    }
}

fn options(session_id: Option<&str>) -> StreamOptions {
    StreamOptions {
        api_key: Some("test-key".to_string()),
        session_id: session_id.map(str::to_string),
        ..Default::default()
    }
}

#[tokio::test]
async fn known_rejections_retry_with_original_non_strict_preferred_tools() {
    let cases = [
        (GRAMMAR_ERROR, "strict_tool_limits_exceeded"),
        (
            "Too many strict tools (32). The maximum number of strict tools supported is 20.",
            "strict_tool_limits_exceeded",
        ),
        (
            "Schemas contains too many parameters with union types (480 parameters with type arrays or anyOf).",
            "strict_tool_limits_exceeded",
        ),
        (
            "tools.create_ticket.input_schema: property 'x-order' at '#/properties/title' is not supported, because it is not a JSON Schema keyword. Remove it.",
            "strict_tool_schema_unsupported",
        ),
    ];
    for (index, (message, reason)) in cases.into_iter().enumerate() {
        let session = format!("strict-rejection-{index}");
        cleanup_session_resources(Some(&session));
        let (base, payloads, server) = serve_sequence(vec![
            error_response(message, "invalid_request_error"),
            response("200 OK", SUCCESS),
        ])
        .await;
        let model = model(&base);
        let result = provider_for(&model)
            .unwrap()
            .complete(
                &model,
                &context(vec![
                    tool("preferred", Some("prefer")),
                    tool("required", Some("require")),
                    tool("ordinary", None),
                ]),
                options(Some(&session)),
            )
            .await;
        server.await.unwrap();
        assert_eq!(result.stop_reason, StopReason::Stop);
        let payloads = payloads.lock().unwrap();
        assert_eq!(payloads.len(), 2);
        let first = payloads[0]["tools"].as_array().unwrap();
        let second = payloads[1]["tools"].as_array().unwrap();
        assert_eq!(first[0]["strict"], json!(true));
        assert_eq!(
            first[0]["input_schema"]["properties"]["optional"]["anyOf"][1],
            json!({ "type": "null" })
        );
        assert!(second[0].get("strict").is_none());
        assert_eq!(
            second[0]["input_schema"]["properties"]["optional"],
            json!({ "type": "number" })
        );
        assert_eq!(second[0]["input_schema"]["required"], json!(["value"]));
        assert_eq!(second[1], first[1], "require must stay strict");
        assert_eq!(second[2], first[2], "ordinary tool must not change");
        let diagnostics = result.diagnostics.as_ref().unwrap();
        assert_eq!(
            diagnostics[0].diagnostic_type,
            "anthropic_strict_tools_fallback"
        );
        assert_eq!(
            diagnostics[0].details.as_ref().unwrap()["reason"],
            json!(reason)
        );
        cleanup_session_resources(Some(&session));
    }
}

#[tokio::test]
async fn rejected_session_starts_non_strict_and_cleanup_restores_strict_attempt() {
    let session = "remembered-strict-rejection";
    cleanup_session_resources(Some(session));
    let (base, payloads, server) = serve_sequence(vec![
        error_response(GRAMMAR_ERROR, "invalid_request_error"),
        response("200 OK", SUCCESS),
        response("200 OK", SUCCESS),
        response("200 OK", SUCCESS),
        response("200 OK", SUCCESS),
    ])
    .await;
    let model = model(&base);
    let provider = provider_for(&model).unwrap();
    let context = context(vec![tool("lookup", Some("prefer"))]);
    provider
        .complete(&model, &context, options(Some(session)))
        .await;
    provider
        .complete(&model, &context, options(Some(session)))
        .await;
    provider
        .complete(&model, &context, options(Some("unrelated-session")))
        .await;
    cleanup_session_resources(Some(session));
    provider
        .complete(&model, &context, options(Some(session)))
        .await;
    server.await.unwrap();

    let payloads = payloads.lock().unwrap();
    let strict = payloads
        .iter()
        .map(|payload| payload["tools"][0]["strict"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        strict,
        vec![
            json!(true),
            Value::Null,
            Value::Null,
            json!(true),
            json!(true)
        ]
    );
}

#[tokio::test]
async fn required_only_and_unrelated_rejections_are_not_downgraded() {
    for (tools, error_type, message) in [
        (
            vec![tool("lookup", Some("require"))],
            "invalid_request_error",
            GRAMMAR_ERROR,
        ),
        (
            vec![tool("lookup", Some("prefer"))],
            "invalid_request_error",
            "Invalid tool schema",
        ),
        (
            vec![tool("lookup", Some("prefer"))],
            "authentication_error",
            GRAMMAR_ERROR,
        ),
    ] {
        let (base, payloads, server) =
            serve_sequence(vec![error_response(message, error_type)]).await;
        let model = model(&base);
        let result = provider_for(&model)
            .unwrap()
            .complete(&model, &context(tools), options(None))
            .await;
        server.await.unwrap();
        assert_eq!(result.stop_reason, StopReason::Error);
        assert!(result.error_message.unwrap_or_default().contains(message));
        assert!(result.diagnostics.is_none());
        assert_eq!(payloads.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn retrying_provider_recovers_from_schema_enforcement_failure_non_strict() {
    let session = "schema-enforcement-session";
    cleanup_session_resources(Some(session));
    let (base, payloads, server) = serve_sequence(vec![
        response("200 OK", SCHEMA_FAILED),
        response("200 OK", SUCCESS),
    ])
    .await;
    let model = model(&base);
    let inner = provider_for(&model).unwrap();
    let provider = RetryingProvider {
        inner,
        policy: RetryPolicy {
            enabled: true,
            max_retries: 1,
            base_delay_ms: 0,
            max_agent_delay_ms: Some(0),
        },
        on_retry_scheduled: None,
    };
    let result = provider
        .complete(
            &model,
            &context(vec![
                tool("preferred", Some("prefer")),
                tool("required", Some("require")),
            ]),
            options(Some(session)),
        )
        .await;
    server.await.unwrap();
    assert_eq!(result.stop_reason, StopReason::Stop);
    let payloads = payloads.lock().unwrap();
    assert_eq!(payloads.len(), 2);
    assert_eq!(payloads[0]["tools"][0]["strict"], json!(true));
    assert!(payloads[1]["tools"][0].get("strict").is_none());
    assert_eq!(payloads[1]["tools"][1]["strict"], json!(true));

    // The raw stop reason has a specific retryable terminal mapping too.
    let mut failed = tack_ai::AssistantMessage::pending(&model);
    failed.stop_reason = StopReason::Error;
    failed.error_message = Some(
        "Claude's output did not match a strict schema (schema_enforcement_failed); the request can be sent again".to_string(),
    );
    assert!(is_retryable_assistant_error(&failed));
    cleanup_session_resources(Some(session));
}
