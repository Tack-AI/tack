//! Anthropic Messages API adapter. Lean port of
//! `packages/ai/src/api/anthropic-messages.ts` — request bodies are built as
//! raw `serde_json::Value` (mirroring the TS dynamic-object style) and SSE is
//! parsed via `eventsource-stream`.
//!
//! MVP scope vs the TS original: no deferred tools / tool_reference, no
//! server-side fallbacks, no Copilot headers, no onPayload/onResponse hooks.
//! OAuth Bearer tokens (sk-ant-oat*) are supported with Claude Code identity
//! headers.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::api::fail;
use crate::provider::{CacheRetention, StreamOptions};
use crate::stream::{AssistantMessageEvent, AssistantMessageEventSender};
use crate::streaming_json::ToolCallArgumentsStream;
use crate::transform::transform_messages;
use crate::types::{
    AssistantMessage, ContentBlock, Context, InputContentBlock, Message, Model, StopReason,
    ThinkingLevel, ToolDefinition, ToolResultMessage, UserContent, calculate_cost,
};

const ANTHROPIC_VERSION: &str = "2023-06-01";
const INTERLEAVED_THINKING_BETA: &str = "interleaved-thinking-2025-05-14";
const CLAUDE_CODE_VERSION: &str = "2.1.75";
const TACK_USER_AGENT: &str = concat!("tack/", env!("CARGO_PKG_VERSION"));

/// Compatibility overrides for Anthropic-compatible APIs
/// (`AnthropicMessagesCompat` in TS). Unknown fields are ignored.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AnthropicCompat {
    pub supports_long_cache_retention: Option<bool>,
    pub supports_temperature: Option<bool>,
    pub allow_empty_signature: Option<bool>,
    pub force_adaptive_thinking: Option<bool>,
    pub supports_eager_tool_input_streaming: Option<bool>,
    pub supports_cache_control_on_tools: Option<bool>,
    pub supports_strict_tools: Option<bool>,
    /// Moonshot/Kimi-style caching: the server only honors a request-level
    /// `cache_control` field and ignores message-body markers. When set, the
    /// marker is emitted at the top level instead of on system/message/tool
    /// blocks (without it, prefixes are read-only — never written). The
    /// top-level marker always carries an explicit `ttl` (`"5m"`/`"1h"`),
    /// matching Kimi's documented Messages contract.
    pub top_level_cache_control: Option<bool>,
    /// Send session-affinity headers from `StreamOptions::session_id`.
    /// Defaults to true for OpenRouter endpoints, false otherwise.
    pub send_session_affinity_headers: Option<bool>,
    /// `"openrouter"` selects `x-session-id`; unset/other formats use
    /// `x-session-affinity` on the Anthropic protocol.
    pub session_affinity_format: Option<String>,
}

impl AnthropicCompat {
    fn for_model(model: &Model) -> Self {
        model
            .compat
            .as_ref()
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default)]
pub struct AnthropicMessagesProvider;

impl crate::provider::Provider for AnthropicMessagesProvider {
    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: StreamOptions,
    ) -> crate::stream::AssistantMessageEventStream {
        let (sender, stream) = crate::stream::event_stream();
        let model = model.clone();
        let context = context.clone();
        tokio::spawn(async move {
            run(model, context, options, sender).await;
        });
        stream
    }
}

fn is_oauth_token(api_key: &str) -> bool {
    api_key.contains("sk-ant-oat")
}

fn has_auth_header(headers: &BTreeMap<String, String>) -> bool {
    headers.keys().any(|k| {
        let k = k.to_ascii_lowercase();
        k == "authorization" || k == "x-api-key" || k == "cf-aig-authorization"
    })
}

fn resolve_cache_retention(options: &StreamOptions) -> CacheRetention {
    if let Some(r) = options.cache_retention {
        return r;
    }
    if std::env::var("TACK_CACHE_RETENTION").is_ok_and(|v| v == "long") {
        return CacheRetention::Long;
    }
    CacheRetention::Short
}

fn cache_control(retention: CacheRetention, compat: &AnthropicCompat) -> Option<Value> {
    match retention {
        CacheRetention::None => None,
        CacheRetention::Short => Some(json!({ "type": "ephemeral" })),
        CacheRetention::Long => {
            if compat.supports_long_cache_retention.unwrap_or(true) {
                Some(json!({ "type": "ephemeral", "ttl": "1h" }))
            } else {
                Some(json!({ "type": "ephemeral" }))
            }
        }
    }
}

/// `mapThinkingLevelToEffort` from the TS adapter.
fn map_thinking_level_to_effort(model: &Model, level: ThinkingLevel) -> &'static str {
    if let Some(Some(mapped)) = model.thinking_level_value(level) {
        // Caller-provided mapping; trust it matches an Anthropic effort value.
        return match mapped.as_str() {
            "low" => "low",
            "medium" => "medium",
            "high" => "high",
            "xhigh" => "xhigh",
            "max" => "max",
            _ => "high",
        };
    }
    match level {
        ThinkingLevel::Minimal | ThinkingLevel::Low => "low",
        ThinkingLevel::Medium => "medium",
        _ => "high",
    }
}

/// Normalize tool call IDs to Anthropic's required pattern and length.
fn normalize_tool_call_id(id: &str) -> String {
    let normalized: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    normalized
}

/// Convert text/image content blocks to an Anthropic content value: a plain
/// string when there are no images, otherwise a block array.
fn convert_content_blocks(content: &[InputContentBlock]) -> Value {
    let has_images = content
        .iter()
        .any(|c| matches!(c, InputContentBlock::Image { .. }));
    if !has_images {
        return Value::String(
            content
                .iter()
                .filter_map(|c| match c {
                    InputContentBlock::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }

    let mut blocks: Vec<Value> = content
        .iter()
        .map(|block| match block {
            InputContentBlock::Text { text, .. } => json!({ "type": "text", "text": text }),
            InputContentBlock::Image { data, mime_type } => json!({
                "type": "image",
                "source": { "type": "base64", "media_type": mime_type, "data": data },
            }),
        })
        .collect();

    let has_text = blocks.iter().any(|b| b["type"] == "text");
    if !has_text {
        blocks.insert(0, json!({ "type": "text", "text": "(see attached image)" }));
    }
    Value::Array(blocks)
}

fn convert_tool_result(msg: &ToolResultMessage) -> Value {
    json!({
        "type": "tool_result",
        "tool_use_id": msg.tool_call_id,
        "content": convert_content_blocks(&msg.content),
        "is_error": msg.is_error,
    })
}

/// TS defaultSupportsToolReferences: first-party Anthropic models except
/// Haiku and models predating tool search (Claude 3.x, Opus/Sonnet 4.0/4.1).
fn supports_tool_references(model: &Model) -> bool {
    if model.provider != "anthropic" || model.id.contains("haiku") {
        return false;
    }
    let Some(version) = model.id.strip_prefix("claude-").and_then(|rest| {
        let mut parts = rest.split('-');
        let family = parts.next()?;
        if !matches!(family, "opus" | "sonnet" | "fable") {
            return None;
        }
        let major: u32 = parts.next()?.parse().ok()?;
        let minor: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
        Some((major, minor))
    }) else {
        return false;
    };
    version.0 > 4 || (version.0 == 4 && version.1 >= 5)
}

/// Port of `convertMessages`: converts transformed pi messages into Anthropic
/// `messages` params, grouping consecutive tool results into one user message.
fn convert_messages(
    transformed: &[Message],
    cache_control: Option<&Value>,
    allow_empty_signature: bool,
) -> Vec<Value> {
    let mut params: Vec<Value> = Vec::new();

    let mut i = 0;
    while i < transformed.len() {
        match &transformed[i] {
            Message::User(u) => match &u.content {
                UserContent::Text(text) => {
                    if !text.trim().is_empty() {
                        params.push(json!({ "role": "user", "content": text }));
                    }
                }
                UserContent::Blocks(blocks) => {
                    let filtered: Vec<Value> = blocks
                        .iter()
                        .filter(|b| match b {
                            InputContentBlock::Text { text, .. } => !text.trim().is_empty(),
                            _ => true,
                        })
                        .map(|b| match b {
                            InputContentBlock::Text { text, .. } => {
                                json!({ "type": "text", "text": text })
                            }
                            InputContentBlock::Image { data, mime_type } => json!({
                                "type": "image",
                                "source": { "type": "base64", "media_type": mime_type, "data": data },
                            }),
                        })
                        .collect();
                    if filtered.is_empty() {
                        i += 1;
                        continue;
                    }
                    params.push(json!({ "role": "user", "content": filtered }));
                }
            },
            Message::Assistant(a) => {
                let mut blocks: Vec<Value> = Vec::new();
                for block in &a.content {
                    match block {
                        ContentBlock::Text { text, .. } => {
                            if text.trim().is_empty() {
                                continue;
                            }
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                        ContentBlock::Thinking {
                            thinking,
                            thinking_signature,
                            redacted,
                        } => {
                            if *redacted == Some(true) {
                                if let Some(sig) = thinking_signature {
                                    blocks
                                        .push(json!({ "type": "redacted_thinking", "data": sig }));
                                }
                                continue;
                            }
                            let has_signature = thinking_signature
                                .as_ref()
                                .is_some_and(|s| !s.trim().is_empty());
                            if thinking.trim().is_empty() && !has_signature {
                                continue;
                            }
                            if !has_signature {
                                // Missing signature (e.g. aborted stream): convert
                                // to plain text unless the model opts into empty
                                // signatures.
                                if allow_empty_signature {
                                    blocks.push(json!({
                                        "type": "thinking",
                                        "thinking": thinking,
                                        "signature": "",
                                    }));
                                } else {
                                    blocks.push(json!({ "type": "text", "text": thinking }));
                                }
                            } else {
                                blocks.push(json!({
                                    "type": "thinking",
                                    "thinking": thinking,
                                    "signature": thinking_signature,
                                }));
                            }
                        }
                        ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                            ..
                        } => {
                            blocks.push(json!({
                                "type": "tool_use",
                                "id": id,
                                "name": name,
                                "input": arguments,
                            }));
                        }
                        ContentBlock::Image { .. } => {}
                    }
                }
                if blocks.is_empty() {
                    i += 1;
                    continue;
                }
                params.push(json!({ "role": "assistant", "content": blocks }));
            }
            Message::ToolResult(_) => {
                // Collect all consecutive toolResult messages into one user
                // message (required by Anthropic, and z.ai's endpoint).
                let mut tool_results: Vec<Value> = Vec::new();
                while i < transformed.len() {
                    if let Message::ToolResult(t) = &transformed[i] {
                        tool_results.push(convert_tool_result(t));
                        i += 1;
                    } else {
                        break;
                    }
                }
                i = i.saturating_sub(1); // outer loop increments
                params.push(json!({ "role": "user", "content": tool_results }));
            }
            // The caller collapses transcripts before building the Context, so
            // system messages should not arrive; skip defensively (Anthropic
            // has no in-place system role in this port).
            Message::System(_) => {}
        }
        i += 1;
    }

    // Add cache_control to the last user message to cache conversation history.
    if let Some(cc) = cache_control
        && let Some(last) = params.last_mut()
        && last["role"] == "user"
    {
        match &mut last["content"] {
            Value::Array(blocks) => {
                if let Some(last_block) = blocks.last_mut() {
                    last_block["cache_control"] = cc.clone();
                }
            }
            Value::String(text) => {
                let text = text.clone();
                last["content"] = json!([{ "type": "text", "text": text, "cache_control": cc }]);
            }
            _ => {}
        }
    }

    params
}

const ANTHROPIC_STRICT_UNSUPPORTED_KEYWORDS: &[&str] = &[
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "maxItems",
    "uniqueItems",
    "minContains",
    "maxContains",
    "minProperties",
    "maxProperties",
];
const ANTHROPIC_STRICT_STRING_FORMATS: &[&str] = &[
    "date-time",
    "time",
    "date",
    "duration",
    "email",
    "hostname",
    "uri",
    "ipv4",
    "ipv6",
    "uuid",
];

fn is_anthropic_strict_unsupported_keyword(key: &str, value: &Value) -> bool {
    if ANTHROPIC_STRICT_UNSUPPORTED_KEYWORDS.contains(&key) {
        return true;
    }
    if key == "minItems" {
        return value != &json!(0) && value != &json!(1);
    }
    key == "format"
        && value
            .as_str()
            .is_none_or(|format| !ANTHROPIC_STRICT_STRING_FORMATS.contains(&format))
}

#[cfg(test)]
fn convert_tools(
    tools: &[ToolDefinition],
    cache_control: Option<&Value>,
    defer_capable: bool,
    compat: &AnthropicCompat,
) -> Result<Vec<Value>, String> {
    convert_tools_with_policy(tools, cache_control, defer_capable, compat, false)
}

fn convert_tools_with_policy(
    tools: &[ToolDefinition],
    cache_control: Option<&Value>,
    defer_capable: bool,
    compat: &AnthropicCompat,
    disable_preferred_strict_tools: bool,
) -> Result<Vec<Value>, String> {
    let eager = compat.supports_eager_tool_input_streaming.unwrap_or(true);
    let cache_on_tools = compat.supports_cache_control_on_tools.unwrap_or(true);
    let supports_strict = compat.supports_strict_tools.unwrap_or(false);
    tools
        .iter()
        .enumerate()
        .map(|(index, tool)| {
            // Only `prefer` can be downgraded after a provider rejection.
            // `require` continues through strict resolution and still fails.
            let strict = if disable_preferred_strict_tools
                && crate::constrained_sampling::prefers_json_schema_strict_sampling(tool)
            {
                None
            } else {
                crate::constrained_sampling::resolve_json_schema_strict_with(
                    tool,
                    supports_strict,
                    &is_anthropic_strict_unsupported_keyword,
                )?
            } == Some(true);
            let schema = if strict {
                crate::constrained_sampling::make_strict_json_schema_with(
                    &tool.parameters,
                    &is_anthropic_strict_unsupported_keyword,
                )
                .map_err(|e| format!("Tool \"{}\": {e}", tool.name))?
            } else {
                tool.parameters.clone()
            };
            let mut input_schema = json!({
                "type": "object",
                "properties": schema.get("properties").cloned().unwrap_or_else(|| json!({})),
                "required": schema.get("required").cloned().unwrap_or_else(|| json!([])),
            });
            if strict {
                // TS spreads the strict schema first, then the legacy fields.
                if let (Value::Object(strict_schema), Value::Object(out)) =
                    (&schema, &mut input_schema)
                {
                    for (k, v) in strict_schema {
                        if k != "properties" && k != "required" {
                            out.insert(k.clone(), v.clone());
                        }
                    }
                }
            } else if let (Value::Object(schema), Value::Object(out)) = (&schema, &mut input_schema)
            {
                // Anthropic accepts these root fields even without strict tools.
                // Other fields (title, anyOf, etc.) remain outside its schema subset.
                for key in ["additionalProperties", "$defs", "definitions"] {
                    if let Some(value) = schema.get(key) {
                        out.insert(key.to_string(), value.clone());
                    }
                }
            }
            let mut out = json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": input_schema,
            });
            if eager {
                out["eager_input_streaming"] = json!(true);
            }
            if strict {
                out["strict"] = json!(true);
            }
            if tool.defer_loading && defer_capable {
                out["defer_loading"] = json!(true);
            }
            if cache_on_tools
                && let Some(cc) = cache_control
                && index == tools.len() - 1
            {
                out["cache_control"] = cc.clone();
            }
            Ok(out)
        })
        .collect()
}

struct BuiltParams {
    params: Value,
    /// True only when a `prefer` tool was actually emitted in strict mode.
    has_preferred_strict_tools: bool,
}

#[cfg(test)]
fn build_params(
    model: &Model,
    context: &Context,
    is_oauth: bool,
    options: &StreamOptions,
    compat: &AnthropicCompat,
    retention: CacheRetention,
) -> Result<Value, String> {
    Ok(
        build_params_with_policy(model, context, is_oauth, options, compat, retention, false)?
            .params,
    )
}

fn build_params_with_policy(
    model: &Model,
    context: &Context,
    is_oauth: bool,
    options: &StreamOptions,
    compat: &AnthropicCompat,
    retention: CacheRetention,
    disable_preferred_strict_tools: bool,
) -> Result<BuiltParams, String> {
    let cc = cache_control(retention, compat);
    // Top-level mode (Moonshot/Kimi): body markers are server-ignored, so
    // skip them and emit the request-level field at the end instead.
    let top_level_cc = compat.top_level_cache_control.unwrap_or(false);
    let block_cc = if top_level_cc { None } else { cc.as_ref() };
    let transformed = transform_messages(
        context.messages.as_slice(),
        model,
        Some(&normalize_tool_call_id),
    );

    let max_tokens = crate::simple_options::clamp_max_tokens_to_context(
        model,
        context,
        options.max_tokens.unwrap_or(model.max_tokens),
    );

    // Deferred tools: only engaged when some tool opts in AND the model
    // supports tool references (defer_loading flag on declarations).
    let defer_capable = supports_tool_references(model);

    let mut params = json!({
        "model": model.id,
        "messages": convert_messages(&transformed, block_cc, compat.allow_empty_signature.unwrap_or(false)),
        "max_tokens": max_tokens,
        "stream": true,
    });

    // System prompt. OAuth tokens must present the Claude Code identity first.
    let mut system_blocks: Vec<Value> = Vec::new();
    if is_oauth {
        let mut block = json!({ "type": "text", "text": "You are Claude Code, Anthropic's official CLI for Claude." });
        if let Some(cc) = block_cc {
            block["cache_control"] = cc.clone();
        }
        system_blocks.push(block);
    }
    if let Some(system_prompt) = &context.system_prompt {
        let mut block = json!({ "type": "text", "text": system_prompt });
        if let Some(cc) = block_cc {
            block["cache_control"] = cc.clone();
        }
        system_blocks.push(block);
    }
    if !system_blocks.is_empty() {
        params["system"] = Value::Array(system_blocks);
    }

    // Temperature is incompatible with extended thinking and unsupported on
    // some newer models.
    let thinking_enabled = model.reasoning && options.reasoning.is_some();
    if let Some(temperature) = options.temperature
        && !thinking_enabled
        && compat.supports_temperature.unwrap_or(true)
    {
        params["temperature"] = json!(temperature);
    }

    let mut has_preferred_strict_tools = false;
    if !context.tools.is_empty() {
        let converted = convert_tools_with_policy(
            &context.tools,
            block_cc,
            defer_capable,
            compat,
            disable_preferred_strict_tools,
        )?;
        has_preferred_strict_tools =
            context
                .tools
                .iter()
                .zip(converted.iter())
                .any(|(tool, definition)| {
                    definition["strict"] == json!(true)
                        && crate::constrained_sampling::prefers_json_schema_strict_sampling(tool)
                });
        params["tools"] = Value::Array(converted);
    }

    if model.reasoning {
        match options.reasoning {
            Some(level) => {
                if compat.force_adaptive_thinking == Some(true) {
                    params["thinking"] = json!({ "type": "adaptive", "display": "summarized" });
                    let effort = map_thinking_level_to_effort(model, level);
                    params["output_config"] = json!({ "effort": effort });
                } else {
                    let budgets = options.thinking_budgets.unwrap_or_default();
                    let mut budget = budgets.for_level(level) as u64;
                    let max_tokens = max_tokens as u64;
                    if max_tokens <= budget {
                        budget = max_tokens.saturating_sub(1024);
                    }
                    params["thinking"] = json!({
                        "type": "enabled",
                        "budget_tokens": budget,
                        "display": "summarized",
                    });
                }
            }
            None => {
                // thinking disabled: omit entirely only when the model marks
                // "off" as unsupported (thinkingLevelMap.off === null).
                let off_is_null = model
                    .thinking_level_map
                    .as_ref()
                    .and_then(|m| m.get("off"))
                    .is_some_and(|v| v.is_none());
                if !off_is_null {
                    params["thinking"] = json!({ "type": "disabled" });
                }
            }
        }
    }

    if let Some(choice) = options.tool_choice {
        params["tool_choice"] = json!({
            "type": match choice {
                crate::provider::ToolChoice::Auto => "auto",
                crate::provider::ToolChoice::None => "none",
            }
        });
    }

    // Moonshot/Kimi top-level cache_control (body markers were skipped).
    // Kimi's documented Messages contract always carries an explicit ttl
    // ("5m"/"1h") at the top level; pin "5m" on the bare Short marker
    // instead of relying on the server's undocumented no-ttl default.
    // Anthropic-native body markers keep the bare form for TS parity.
    if top_level_cc && let Some(cc) = &cc {
        let mut cc = cc.clone();
        if cc.get("ttl").is_none() {
            cc["ttl"] = json!("5m");
        }
        params["cache_control"] = cc;
    }

    Ok(BuiltParams {
        params,
        has_preferred_strict_tools,
    })
}

const SCHEMA_ENFORCEMENT_FAILED: &str = "schema_enforcement_failed";

fn map_stop_reason(
    reason: &str,
    stop_details: Option<&Value>,
) -> Result<(StopReason, Option<String>), String> {
    Ok(match reason {
        "end_turn" | "pause_turn" | "stop_sequence" => (StopReason::Stop, None),
        "max_tokens" => (StopReason::Length, None),
        "tool_use" => (StopReason::ToolUse, None),
        "refusal" => {
            let explanation = stop_details
                .and_then(|d| d.get("explanation"))
                .and_then(|e| e.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "The model refused to complete the request".to_string());
            (StopReason::Error, Some(explanation))
        }
        "sensitive" => (
            StopReason::Error,
            Some("Provider stopped with: sensitive".to_string()),
        ),
        SCHEMA_ENFORCEMENT_FAILED => (
            StopReason::Error,
            Some(format!(
                "Claude's output did not match a strict schema ({SCHEMA_ENFORCEMENT_FAILED}); the request can be sent again"
            )),
        ),
        other => return Err(format!("Unhandled stop reason: {other}")),
    })
}

fn append_strict_fallback_diagnostic(
    output: &mut AssistantMessage,
    reason: &str,
    error_message: Option<String>,
) {
    let diagnostic = crate::types::AssistantMessageDiagnostic {
        diagnostic_type: "anthropic_strict_tools_fallback".to_string(),
        timestamp: crate::types::now_millis(),
        error: error_message.map(|message| crate::types::DiagnosticErrorInfo {
            name: None,
            message,
            stack: None,
            code: None,
        }),
        details: Some(BTreeMap::from([("reason".to_string(), json!(reason))])),
    };
    output
        .diagnostics
        .get_or_insert_with(Vec::new)
        .push(diagnostic);
}

/// `send_with_retry` returns permanent HTTP failures as formatted text. Only
/// a real Anthropic 400 invalid_request_error is eligible for downgrade;
/// similarly worded transport errors, SSE errors, and hook errors are not.
fn initial_strict_rejection_reason(
    error: &crate::api::ApiError,
) -> Option<crate::api::strict_tool_rejections::StrictToolRejectionReason> {
    let crate::api::ApiError::Failed(message) = error else {
        return None;
    };
    let (status, body) = message.split_once(": ")?;
    if status != "400" && !status.starts_with("400 ") {
        return None;
    }
    let value: Value = serde_json::from_str(body).ok()?;
    let provider_error = value.get("error").unwrap_or(&value);
    if provider_error.get("type").and_then(Value::as_str) != Some("invalid_request_error") {
        return None;
    }
    let provider_message = provider_error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or(message);
    crate::api::strict_tool_rejections::strict_tool_rejection_reason(provider_message)
}

/// Streaming block bookkeeping: maps Anthropic content-block indices to
/// positions in `output.content`, plus the scratch partial-JSON buffer.
#[derive(Debug)]
struct BlockState {
    api_index: usize,
    partial_json: ToolCallArgumentsStream,
}

fn preview_unfinished_tool_arguments(blocks: &mut [BlockState], output: &mut AssistantMessage) {
    for (pos, block) in blocks.iter_mut().enumerate() {
        if block.partial_json.is_empty() {
            continue;
        }
        if let Some(preview) = block.partial_json.preview_final()
            && let Some(ContentBlock::ToolCall { arguments, .. }) = output.content.get_mut(pos)
        {
            *arguments = preview;
        }
    }
}

fn update_usage_from_json(usage_json: &Value, output: &mut AssistantMessage, model: &Model) {
    let get_u64 = |key: &str| usage_json.get(key).and_then(Value::as_u64);
    if let Some(v) = get_u64("input_tokens") {
        output.usage.input = v;
    }
    if let Some(v) = get_u64("output_tokens") {
        output.usage.output = v;
    }
    if let Some(v) = get_u64("cache_read_input_tokens") {
        output.usage.cache_read = v;
    }
    if let Some(v) = get_u64("cache_creation_input_tokens") {
        output.usage.cache_write = v;
    }
    if let Some(v) = usage_json
        .get("cache_creation")
        .and_then(|c| c.get("ephemeral_1h_input_tokens"))
        .and_then(Value::as_u64)
    {
        output.usage.cache_write_1h = Some(v);
    }
    if let Some(v) = usage_json
        .get("output_tokens_details")
        .and_then(|d| d.get("thinking_tokens"))
        .and_then(Value::as_u64)
    {
        output.usage.reasoning = Some(v);
    }
    output.usage.total_tokens = output.usage.input
        + output.usage.output
        + output.usage.cache_read
        + output.usage.cache_write;
    calculate_cost(model, &mut output.usage);
}

async fn run(
    model: Model,
    context: Context,
    options: StreamOptions,
    sender: AssistantMessageEventSender,
) {
    let cancel: CancellationToken = options.cancel.clone();
    let mut output = AssistantMessage::pending(&model);
    let mut coalescer = crate::api::DeltaCoalescer::new();

    // --- auth ---
    let api_key = options.api_key.clone();
    if api_key.is_none() && !has_auth_header(&options.headers) {
        coalescer.flush_into(&sender, &output);
        fail!(
            output,
            sender,
            format!("No API key for provider: {}", model.provider),
            false
        );
    }
    let is_oauth = api_key.as_ref().is_some_and(|k| is_oauth_token(k));

    let compat = AnthropicCompat::for_model(&model);
    let retention = resolve_cache_retention(&options);

    // --- request ---
    let client = crate::api::http_client();
    // TS uses the SDK's beta surface (`client.beta.messages.create`), which
    // posts to `/v1/messages?beta=true`.
    let url = format!(
        "{}/v1/messages?beta=true",
        model.base_url.trim_end_matches('/')
    );

    // Beta headers.
    let mut betas: Vec<String> = Vec::new();
    if is_oauth {
        betas.push("claude-code-20250219".to_string());
        betas.push("oauth-2025-04-20".to_string());
    }
    let thinking_enabled = model.reasoning && options.reasoning.is_some();
    if thinking_enabled && compat.force_adaptive_thinking != Some(true) {
        betas.push(INTERLEAVED_THINKING_BETA.to_string());
    }

    let mut disable_preferred_strict_tools =
        crate::api::strict_tool_rejections::have_strict_tools_been_rejected(
            options.session_id.as_deref(),
        );
    let (response, has_preferred_strict_tools) = loop {
        let built = match build_params_with_policy(
            &model,
            &context,
            is_oauth,
            &options,
            &compat,
            retention,
            disable_preferred_strict_tools,
        ) {
            Ok(built) => built,
            Err(e) => {
                coalescer.flush_into(&sender, &output);
                fail!(output, sender, e, false);
            }
        };
        let has_preferred_strict_tools = built.has_preferred_strict_tools;
        let params = built.params;
        let build_request = || {
            let mut request = client
                .post(&url)
                .header("content-type", "application/json")
                .header("accept", "application/json")
                .header("anthropic-version", ANTHROPIC_VERSION);
            if !betas.is_empty() {
                request = request.header("anthropic-beta", betas.join(","));
            }
            // Auth headers.
            if let Some(key) = &api_key {
                if is_oauth {
                    request = request
                        .header("authorization", format!("Bearer {key}"))
                        .header("user-agent", format!("claude-cli/{CLAUDE_CODE_VERSION}"))
                        .header("x-app", "cli");
                } else {
                    request = request
                        .header("x-api-key", key)
                        .header("user-agent", TACK_USER_AGENT);
                }
            } else {
                request = request.header("user-agent", TACK_USER_AGENT);
            }
            // Model headers, then per-request headers override.
            if let Some(headers) = &model.headers {
                for (k, v) in headers {
                    request = request.header(k, v);
                }
            }
            let is_openrouter =
                model.provider == "openrouter" || model.base_url.contains("openrouter.ai");
            if compat
                .send_session_affinity_headers
                .unwrap_or(is_openrouter)
                && retention != CacheRetention::None
                && let Some(session_id) = &options.session_id
            {
                let header = if compat.session_affinity_format.as_deref() == Some("openrouter")
                    || (compat.session_affinity_format.is_none() && is_openrouter)
                {
                    "x-session-id"
                } else {
                    "x-session-affinity"
                };
                if !crate::provider::has_header(&options.headers, header) {
                    request = request.header(header, session_id);
                }
            }
            if let Some((name, value)) = crate::provider::opencode_session_header(&model, &options)
            {
                request = request.header(name, value);
            }
            for (k, v) in &options.headers {
                request = request.header(k, v);
            }
            request.body(params.to_string())
        };

        match crate::api::send_with_retry(
            build_request,
            &cancel,
            &params,
            options.on_http_response.as_ref(),
        )
        .await
        {
            Ok(response) => break (response, has_preferred_strict_tools),
            Err(error) => {
                let rejection = if cancel.is_cancelled()
                    || disable_preferred_strict_tools
                    || !has_preferred_strict_tools
                {
                    None
                } else {
                    initial_strict_rejection_reason(&error)
                };
                if let Some(reason) = rejection {
                    disable_preferred_strict_tools = true;
                    crate::api::strict_tool_rejections::mark_strict_tools_rejected(
                        options.session_id.as_deref(),
                    );
                    append_strict_fallback_diagnostic(
                        &mut output,
                        reason.as_str(),
                        Some(error.to_string()),
                    );
                    continue;
                }
                let aborted = cancel.is_cancelled() || error.is_aborted();
                coalescer.flush_into(&sender, &output);
                fail!(
                    output,
                    sender,
                    format!("Anthropic API error: {error}"),
                    aborted
                );
            }
        }
    };

    coalescer.push(
        &sender,
        &output,
        AssistantMessageEvent::Start {
            partial: output.clone(),
        },
    );

    // --- SSE consumption ---
    let mut sse = crate::api::SseStream::new(response.bytes_stream(), cancel.clone());
    let mut blocks: Vec<BlockState> = Vec::new();
    let mut stream_error: Option<crate::api::ApiError> = None;

    loop {
        let event = match sse.next_event().await {
            Ok(Some(e)) => e,
            Ok(None) => break,
            Err(e) => {
                stream_error = Some(e);
                break;
            }
        };

        if event.event == "error" {
            stream_error = Some(crate::api::ApiError::Failed(event.data));
            break;
        }

        // Only message events carry JSON we understand.
        let data: Value = match crate::api::parse_sse_json(
            &format!("Anthropic SSE event {}", event.event),
            &event.data,
        ) {
            Ok(v) => v,
            Err(e) => {
                stream_error = Some(e);
                break;
            }
        };
        let event_type = data.get("type").and_then(Value::as_str).unwrap_or("");

        match event_type {
            "message_start" => {
                if let Some(message) = data.get("message") {
                    if let Some(id) = message.get("id").and_then(Value::as_str) {
                        output.response_id = Some(id.to_string());
                    }
                    // Keep the requested model ID on `output.model` so
                    // thinking replay through provider-renamed models stays
                    // consistent; record the reported model separately
                    // (TS #9188, same shape as openai_completions/stream.rs).
                    if let Some(m) = message.get("model").and_then(Value::as_str)
                        && !m.is_empty()
                        && m != model.id
                        && output.response_model.is_none()
                    {
                        output.response_model = Some(m.to_string());
                    }
                    if let Some(usage) = message.get("usage") {
                        update_usage_from_json(usage, &mut output, &model);
                    }
                }
            }
            "content_block_start" => {
                let index = data.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let Some(block) = data.get("content_block") else {
                    continue;
                };
                let block_type = block.get("type").and_then(Value::as_str).unwrap_or("");
                match block_type {
                    "text" => {
                        let text = block
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        output.content.push(ContentBlock::Text {
                            text,
                            text_signature: None,
                        });
                        blocks.push(BlockState {
                            api_index: index,
                            partial_json: ToolCallArgumentsStream::new(),
                        });
                        coalescer.push(
                            &sender,
                            &output,
                            AssistantMessageEvent::TextStart {
                                content_index: output.content.len() - 1,
                                partial: output.clone(),
                            },
                        );
                    }
                    "thinking" => {
                        let thinking = block
                            .get("thinking")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let signature = block
                            .get("signature")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        output.content.push(ContentBlock::Thinking {
                            thinking,
                            thinking_signature: Some(signature),
                            redacted: None,
                        });
                        blocks.push(BlockState {
                            api_index: index,
                            partial_json: ToolCallArgumentsStream::new(),
                        });
                        coalescer.push(
                            &sender,
                            &output,
                            AssistantMessageEvent::ThinkingStart {
                                content_index: output.content.len() - 1,
                                partial: output.clone(),
                            },
                        );
                    }
                    "redacted_thinking" => {
                        let data_payload = block
                            .get("data")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        output.content.push(ContentBlock::Thinking {
                            thinking: "[Reasoning redacted]".to_string(),
                            thinking_signature: Some(data_payload),
                            redacted: Some(true),
                        });
                        blocks.push(BlockState {
                            api_index: index,
                            partial_json: ToolCallArgumentsStream::new(),
                        });
                        coalescer.push(
                            &sender,
                            &output,
                            AssistantMessageEvent::ThinkingStart {
                                content_index: output.content.len() - 1,
                                partial: output.clone(),
                            },
                        );
                    }
                    "tool_use" => {
                        let id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let name = block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let input = block.get("input").cloned().unwrap_or_else(|| json!({}));
                        output.content.push(ContentBlock::ToolCall {
                            id,
                            name,
                            arguments: input,
                            arguments_error: None,
                            thought_signature: None,
                            namespace: None,
                        });
                        blocks.push(BlockState {
                            api_index: index,
                            partial_json: ToolCallArgumentsStream::new(),
                        });
                        coalescer.push(
                            &sender,
                            &output,
                            AssistantMessageEvent::ToolCallStart {
                                content_index: output.content.len() - 1,
                                partial: output.clone(),
                            },
                        );
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let index = data.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let Some(delta) = data.get("delta") else {
                    continue;
                };
                let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or("");
                let Some(pos) = blocks.iter().position(|b| b.api_index == index) else {
                    continue;
                };
                match delta_type {
                    "text_delta" => {
                        let text = delta.get("text").and_then(Value::as_str).unwrap_or("");
                        if let Some(ContentBlock::Text { text: t, .. }) =
                            output.content.get_mut(pos)
                        {
                            t.push_str(text);
                        }
                        if let Some(ev) = coalescer.offer(
                            crate::api::DeltaKind::Text,
                            pos,
                            text.to_string(),
                            &output,
                        ) {
                            let _ = sender.push(ev);
                        }
                    }
                    "thinking_delta" => {
                        let text = delta.get("thinking").and_then(Value::as_str).unwrap_or("");
                        if let Some(ContentBlock::Thinking { thinking, .. }) =
                            output.content.get_mut(pos)
                        {
                            thinking.push_str(text);
                        }
                        if let Some(ev) = coalescer.offer(
                            crate::api::DeltaKind::Thinking,
                            pos,
                            text.to_string(),
                            &output,
                        ) {
                            let _ = sender.push(ev);
                        }
                    }
                    "input_json_delta" => {
                        let partial = delta
                            .get("partial_json")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        blocks[pos].partial_json.push_str(partial);
                        // Publish a fresh preview only when a merged delta
                        // event is about to go out (and once more at block
                        // stop below); push_str above still feeds every delta
                        // to the incremental parser.
                        if coalescer.would_flush(
                            crate::api::DeltaKind::ToolCall,
                            pos,
                            partial.len(),
                        ) && let Some(parsed) = blocks[pos].partial_json.preview()
                            && let Some(ContentBlock::ToolCall { arguments, .. }) =
                                output.content.get_mut(pos)
                        {
                            *arguments = parsed;
                        }
                        if let Some(ev) = coalescer.offer(
                            crate::api::DeltaKind::ToolCall,
                            pos,
                            partial.to_string(),
                            &output,
                        ) {
                            let _ = sender.push(ev);
                        }
                    }
                    "signature_delta" => {
                        let sig = delta.get("signature").and_then(Value::as_str).unwrap_or("");
                        if let Some(ContentBlock::Thinking {
                            thinking_signature, ..
                        }) = output.content.get_mut(pos)
                        {
                            thinking_signature
                                .get_or_insert_with(String::new)
                                .push_str(sig);
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                let index = data.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let Some(pos) = blocks.iter().position(|b| b.api_index == index) else {
                    continue;
                };
                match output.content.get_mut(pos) {
                    Some(ContentBlock::Text { text, .. }) => {
                        let content = text.clone();
                        coalescer.push(
                            &sender,
                            &output,
                            AssistantMessageEvent::TextEnd {
                                content_index: pos,
                                content,
                                partial: output.clone(),
                            },
                        );
                    }
                    Some(ContentBlock::Thinking { thinking, .. }) => {
                        let content = thinking.clone();
                        coalescer.push(
                            &sender,
                            &output,
                            AssistantMessageEvent::ThinkingEnd {
                                content_index: pos,
                                content,
                                partial: output.clone(),
                            },
                        );
                    }
                    Some(ContentBlock::ToolCall {
                        arguments,
                        arguments_error,
                        ..
                    }) => {
                        (*arguments, *arguments_error) = blocks[pos].partial_json.finish();
                        // A completed block must not be overwritten by the
                        // tolerant end-of-stream preview fallback.
                        blocks[pos].partial_json.clear();
                        let tool_call = output.content[pos].clone();
                        coalescer.push(
                            &sender,
                            &output,
                            AssistantMessageEvent::ToolCallEnd {
                                content_index: pos,
                                tool_call,
                                partial: output.clone(),
                            },
                        );
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(delta) = data.get("delta")
                    && let Some(reason) = delta.get("stop_reason").and_then(Value::as_str)
                {
                    output.raw_stop_reason = Some(reason.to_string());
                    match map_stop_reason(reason, delta.get("stop_details")) {
                        Ok((stop_reason, error_message)) => {
                            output.stop_reason = stop_reason;
                            output.error_message = error_message;
                        }
                        Err(e) => {
                            stream_error = Some(crate::api::ApiError::Failed(e));
                            break;
                        }
                    }
                }
                if let Some(usage) = data.get("usage") {
                    update_usage_from_json(usage, &mut output, &model);
                }
            }
            "message_stop" => {
                // Terminal marker; the stop reason from message_delta is what
                // matters (TS likewise does not require message_stop — some
                // Anthropic-compatible proxies omit it).
            }
            _ => {} // ping and unknown events
        }
    }

    // --- termination ---
    // Final preview fallback (F13): per-delta previews are throttled to
    // coalescer flushes and block stop, so a proxy that omits
    // content_block_stop would leave the terminal message's tool
    // arguments short of the trailing deltas. Preview every unfinished
    // partial_json once here — covers clean, abort and error exits alike.
    preview_unfinished_tool_arguments(&mut blocks, &mut output);
    let aborted =
        cancel.is_cancelled() || matches!(stream_error, Some(crate::api::ApiError::Aborted));
    if let Some(error) = stream_error {
        coalescer.flush_into(&sender, &output);
        fail!(output, sender, error.to_string(), aborted);
    }
    if output.stop_reason == StopReason::Pending {
        coalescer.flush_into(&sender, &output);
        fail!(
            output,
            sender,
            "Anthropic stream ended without a stop reason".to_string(),
            false
        );
    }
    if output.raw_stop_reason.as_deref() == Some(SCHEMA_ENFORCEMENT_FAILED)
        && has_preferred_strict_tools
    {
        // The response cannot be used. RetryingProvider classifies this stop
        // reason as retryable; its next attempt starts non-strict for prefer
        // tools in this session instead of repeating the same failure.
        crate::api::strict_tool_rejections::mark_strict_tools_rejected(
            options.session_id.as_deref(),
        );
        append_strict_fallback_diagnostic(&mut output, SCHEMA_ENFORCEMENT_FAILED, None);
    }
    if matches!(output.stop_reason, StopReason::Aborted | StopReason::Error) {
        let message = output
            .error_message
            .clone()
            .unwrap_or_else(|| "An unknown error occurred".into());
        let aborted = output.stop_reason == StopReason::Aborted;
        coalescer.flush_into(&sender, &output);
        fail!(output, sender, message, aborted);
    }

    coalescer.flush_into(&sender, &output);
    sender.finish(AssistantMessageEvent::Done {
        reason: output.stop_reason,
        message: output,
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::types::InputContentBlock as ICB;

    fn model(id: &str) -> Model {
        Model {
            rank: None,
            label: None,
            id: id.to_string(),
            name: id.to_string(),
            api: "anthropic-messages".to_string(),
            provider: "anthropic".to_string(),
            base_url: "https://api.anthropic.com".to_string(),
            reasoning: true,
            thinking_level_map: None,
            input: vec![crate::types::InputKind::Text],
            cost: Default::default(),
            context_window: 200_000,
            max_tokens: 8192,
            sampling_params: None,
            headers: None,
            compat: None,
        }
    }

    fn tool_result(id: &str) -> Message {
        Message::ToolResult(ToolResultMessage {
            tool_call_id: id.to_string(),
            tool_name: "read".to_string(),
            content: vec![ICB::text("ok")],
            details: None,
            usage: None,
            is_error: false,
            timestamp: 1,
        })
    }

    #[test]
    fn consecutive_tool_results_group_into_one_user_message() {
        let messages = vec![Message::user("hi"), tool_result("t1"), tool_result("t2")];
        let out = convert_messages(&messages, None, false);
        assert_eq!(out.len(), 2);
        let content = out[1]["content"].as_array().unwrap();
        assert_eq!(content.len(), 2);
        assert_eq!(content[0]["tool_use_id"], "t1");
        assert_eq!(content[1]["tool_use_id"], "t2");
    }

    #[test]
    fn thinking_without_signature_becomes_text_unless_allowed() {
        let m = model("claude-sonnet-4-5");
        let mut a = AssistantMessage::pending(&m);
        a.stop_reason = StopReason::Stop;
        a.content = vec![ContentBlock::Thinking {
            thinking: "hmm".to_string(),
            thinking_signature: None,
            redacted: None,
        }];
        let messages = vec![Message::Assistant(a.clone())];
        let out = convert_messages(&messages, None, false);
        assert_eq!(
            out[0]["content"][0],
            json!({ "type": "text", "text": "hmm" })
        );
        let out = convert_messages(&messages, None, true);
        assert_eq!(
            out[0]["content"][0],
            json!({ "type": "thinking", "thinking": "hmm", "signature": "" })
        );

        // Signed thinking replays as a thinking block.
        a.content = vec![ContentBlock::Thinking {
            thinking: "hmm".to_string(),
            thinking_signature: Some("sig".to_string()),
            redacted: None,
        }];
        let out = convert_messages(&[Message::Assistant(a)], None, false);
        assert_eq!(
            out[0]["content"][0],
            json!({ "type": "thinking", "thinking": "hmm", "signature": "sig" })
        );
    }

    #[test]
    fn cache_control_lands_on_last_block_of_last_user_message() {
        let cc = json!({ "type": "ephemeral" });
        let messages = vec![Message::user("hi")];
        let out = convert_messages(&messages, Some(&cc), false);
        // String content is upgraded to a block array to carry cache_control.
        assert_eq!(
            out[0]["content"],
            json!([{ "type": "text", "text": "hi", "cache_control": cc }])
        );

        // ...but never on an assistant message.
        let m = model("claude-sonnet-4-5");
        let mut a = AssistantMessage::pending(&m);
        a.stop_reason = StopReason::Stop;
        a.content = vec![ContentBlock::text("answer")];
        let out = convert_messages(&[Message::Assistant(a)], Some(&cc), false);
        assert_eq!(out[0]["role"], "assistant");
        assert!(out[0]["content"][0].get("cache_control").is_none());
    }

    #[test]
    fn convert_tools_honors_compat_gates() {
        let tools = vec![ToolDefinition {
            name: "read".to_string(),
            description: "d".to_string(),
            parameters: json!({ "type": "object", "properties": { "p": { "type": "string" } } }),
            defer_loading: false,
            constrained_sampling: None,
        }];
        // Defaults: eager on, cache_control on tools on.
        let cc = json!({ "type": "ephemeral" });
        let out = convert_tools(&tools, Some(&cc), false, &AnthropicCompat::default()).unwrap();
        assert_eq!(out[0]["eager_input_streaming"], json!(true));
        assert_eq!(out[0]["cache_control"], cc);

        // Compat disables both.
        let compat = AnthropicCompat {
            supports_eager_tool_input_streaming: Some(false),
            supports_cache_control_on_tools: Some(false),
            ..Default::default()
        };
        let out = convert_tools(&tools, Some(&cc), false, &compat).unwrap();
        assert!(out[0].get("eager_input_streaming").is_none());
        assert!(out[0].get("cache_control").is_none());
    }

    #[test]
    fn top_level_cache_control_moves_markers_out_of_body() {
        let m = model("kimi-for-coding");
        let context = Context {
            system_prompt: Some("sys".to_string()),
            messages: vec![Message::user("hi")],
            tools: vec![ToolDefinition {
                name: "read".to_string(),
                description: "d".to_string(),
                parameters: json!({ "type": "object", "properties": {} }),
                defer_loading: false,
                constrained_sampling: None,
            }],
        };
        let compat = AnthropicCompat {
            top_level_cache_control: Some(true),
            ..Default::default()
        };
        let options = StreamOptions::default();

        // Short retention: top-level ephemeral marker with an explicit 5m
        // ttl (Kimi's contract documents no ttl-less default), no body
        // markers.
        let params = build_params(
            &m,
            &context,
            false,
            &options,
            &compat,
            CacheRetention::Short,
        )
        .unwrap();
        assert_eq!(
            params["cache_control"],
            json!({ "type": "ephemeral", "ttl": "5m" })
        );
        assert!(params["system"][0].get("cache_control").is_none());
        if let Value::Array(blocks) = &params["messages"][0]["content"] {
            assert!(blocks.iter().all(|b| b.get("cache_control").is_none()));
        }
        assert!(params["tools"][0].get("cache_control").is_none());

        // Long retention: ttl 1h at the top level.
        let params =
            build_params(&m, &context, false, &options, &compat, CacheRetention::Long).unwrap();
        assert_eq!(
            params["cache_control"],
            json!({ "type": "ephemeral", "ttl": "1h" })
        );

        // Retention none: no marker anywhere.
        let params =
            build_params(&m, &context, false, &options, &compat, CacheRetention::None).unwrap();
        assert!(params.get("cache_control").is_none());

        // Default message-level mode unchanged: marker stays in the body and
        // never appears at the top level.
        let params = build_params(
            &m,
            &context,
            false,
            &options,
            &AnthropicCompat::default(),
            CacheRetention::Short,
        )
        .unwrap();
        assert!(params.get("cache_control").is_none());
        assert_eq!(
            params["messages"][0]["content"][0]["cache_control"],
            json!({ "type": "ephemeral" })
        );
    }

    #[test]
    fn convert_tools_applies_strict_schema_when_declared() {
        let tools = vec![ToolDefinition {
            name: "read".to_string(),
            description: "d".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "p": { "type": "string" } },
            }),
            defer_loading: false,
            constrained_sampling: Some(
                crate::constrained_sampling::ConstrainedSampling::JsonSchema { strict: None },
            ),
        }];
        let compat = AnthropicCompat {
            supports_strict_tools: Some(true),
            ..Default::default()
        };
        let out = convert_tools(&tools, None, false, &compat).unwrap();
        assert_eq!(out[0]["strict"], json!(true));
        // Strict conversion made the property required + nullable.
        assert_eq!(out[0]["input_schema"]["required"], json!(["p"]));
        assert_eq!(out[0]["input_schema"]["additionalProperties"], json!(false));

        // Without provider support, strict is not emitted.
        let out = convert_tools(&tools, None, false, &AnthropicCompat::default()).unwrap();
        assert!(out[0].get("strict").is_none());
    }

    #[test]
    fn anthropic_unsupported_keywords_fall_back_only_for_prefer() {
        let make_tool = |strict: &str| ToolDefinition {
            name: strict.to_string(),
            description: "d".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "count": { "type": "number", "minimum": 1 }
                },
                "required": ["count"]
            }),
            defer_loading: false,
            constrained_sampling: Some(
                crate::constrained_sampling::ConstrainedSampling::JsonSchema {
                    strict: Some(strict.to_string()),
                },
            ),
        };
        let compat = AnthropicCompat {
            supports_strict_tools: Some(true),
            ..Default::default()
        };
        let preferred = convert_tools(&[make_tool("prefer")], None, false, &compat).unwrap();
        assert!(preferred[0].get("strict").is_none());
        assert_eq!(
            preferred[0]["input_schema"]["properties"]["count"]["minimum"],
            json!(1)
        );
        let error = convert_tools(&[make_tool("require")], None, false, &compat).unwrap_err();
        assert!(
            error.contains("requires JSON-schema constrained sampling"),
            "{error}"
        );
        assert!(error.contains("minimum"), "{error}");
    }

    #[test]
    fn fallback_disables_prefer_but_never_require() {
        let make_tool = |strict: &str| ToolDefinition {
            name: strict.to_string(),
            description: "d".to_string(),
            parameters: json!({
                "type": "object",
                "properties": { "value": { "type": "string" } },
                "required": ["value"]
            }),
            defer_loading: false,
            constrained_sampling: Some(
                crate::constrained_sampling::ConstrainedSampling::JsonSchema {
                    strict: Some(strict.to_string()),
                },
            ),
        };
        let tools = vec![make_tool("prefer"), make_tool("require")];
        let compat = AnthropicCompat {
            supports_strict_tools: Some(true),
            ..Default::default()
        };
        let initial = convert_tools_with_policy(&tools, None, false, &compat, false).unwrap();
        let fallback = convert_tools_with_policy(&tools, None, false, &compat, true).unwrap();
        assert_eq!(initial[0]["strict"], json!(true));
        assert_eq!(initial[1]["strict"], json!(true));
        assert!(fallback[0].get("strict").is_none());
        assert_eq!(fallback[1], initial[1]);
    }

    #[test]
    fn schema_enforcement_failure_is_a_retryable_provider_error() {
        let (stop, error) = map_stop_reason(SCHEMA_ENFORCEMENT_FAILED, None).unwrap();
        assert_eq!(stop, StopReason::Error);
        let error = error.unwrap();
        assert!(error.contains(SCHEMA_ENFORCEMENT_FAILED));
        assert!(crate::retry::is_retryable_error_message(&error));

        let body = json!({
            "type": "error",
            "error": { "type": "invalid_request_error", "message": "The compiled grammar is too large" }
        });
        assert!(
            initial_strict_rejection_reason(&crate::api::ApiError::Failed(format!(
                "500 Internal Server Error: {body}"
            )))
            .is_none()
        );
        assert!(
            initial_strict_rejection_reason(&crate::api::ApiError::Failed(
                "The compiled grammar is too large".to_string()
            ))
            .is_none()
        );
    }

    #[test]
    fn convert_tools_non_strict_preserves_only_supported_root_schema_fields() {
        let parameters = json!({
            "type": "object",
            "title": "drop me",
            "anyOf": [{ "type": "object" }],
            "$defs": { "value": { "type": "string" } },
            "definitions": { "legacy": { "type": "integer" } },
            "properties": {
                "value": { "$ref": "#/$defs/value" },
                "legacy": { "$ref": "#/definitions/legacy" },
            },
            "required": ["value", "legacy"],
        });
        let tools = [json!(false), json!({ "type": "string" })]
            .into_iter()
            .enumerate()
            .map(|(index, additional_properties)| {
                let mut parameters = parameters.clone();
                parameters["additionalProperties"] = additional_properties;
                ToolDefinition {
                    name: format!("read-{index}"),
                    description: "d".to_string(),
                    parameters,
                    defer_loading: false,
                    constrained_sampling: None,
                }
            })
            .collect::<Vec<_>>();

        let out = convert_tools(&tools, None, false, &AnthropicCompat::default()).unwrap();
        assert_eq!(out[0]["input_schema"]["additionalProperties"], json!(false));
        assert_eq!(
            out[1]["input_schema"]["additionalProperties"],
            json!({ "type": "string" })
        );
        for tool in &out {
            let schema = &tool["input_schema"];
            assert_eq!(schema["$defs"], json!({ "value": { "type": "string" } }));
            assert_eq!(
                schema["definitions"],
                json!({ "legacy": { "type": "integer" } })
            );
            assert_eq!(
                schema["properties"]["value"]["$ref"],
                json!("#/$defs/value")
            );
            assert_eq!(
                schema["properties"]["legacy"]["$ref"],
                json!("#/definitions/legacy")
            );
            assert!(schema.get("title").is_none());
            assert!(schema.get("anyOf").is_none());
        }
    }

    #[test]
    fn thinking_budget_is_clamped_below_max_tokens() {
        let m = model("claude-sonnet-4-5");
        let context = Context {
            system_prompt: None,
            messages: vec![Message::user("hi")],
            tools: vec![],
        };
        let options = StreamOptions {
            reasoning: Some(ThinkingLevel::High), // default budget 16384
            max_tokens: Some(4096),
            ..Default::default()
        };
        let params = build_params(
            &m,
            &context,
            false,
            &options,
            &AnthropicCompat::default(),
            CacheRetention::None,
        )
        .unwrap();
        // budget clamped to max_tokens - 1024, and temperature omitted while
        // thinking is enabled.
        assert_eq!(params["thinking"]["budget_tokens"], json!(4096 - 1024));
        let options = StreamOptions {
            reasoning: Some(ThinkingLevel::High),
            max_tokens: Some(4096),
            temperature: Some(0.7),
            ..Default::default()
        };
        let params = build_params(
            &m,
            &context,
            false,
            &options,
            &AnthropicCompat::default(),
            CacheRetention::None,
        )
        .unwrap();
        assert!(params.get("temperature").is_none());
    }

    #[test]
    fn eof_previews_trailing_tool_delta_without_overwriting_completed_error() {
        let m = model("claude-sonnet-4-5");
        let mut output = AssistantMessage::pending(&m);

        let mut trailing = ToolCallArgumentsStream::new();
        trailing.push_str(r#"{"path":"README.md""#);
        let mut completed = ToolCallArgumentsStream::new();
        completed.push_str(r#"{"mode":.5}"#);
        let (completed_arguments, completed_error) = completed.finish();
        assert!(completed_error.is_some());
        // This is the content_block_stop lifecycle: strict finalization,
        // then clear so the tolerant EOF pass cannot revisit the block.
        completed.clear();

        output.content = vec![
            ContentBlock::ToolCall {
                id: "open".into(),
                name: "read".into(),
                arguments: json!({}),
                arguments_error: None,
                thought_signature: None,
                namespace: None,
            },
            ContentBlock::ToolCall {
                id: "done".into(),
                name: "write".into(),
                arguments: completed_arguments,
                arguments_error: completed_error,
                thought_signature: None,
                namespace: None,
            },
        ];
        let completed_snapshot = output.content[1].clone();
        let mut blocks = vec![
            BlockState {
                api_index: 7,
                partial_json: trailing,
            },
            BlockState {
                api_index: 8,
                partial_json: completed,
            },
        ];

        preview_unfinished_tool_arguments(&mut blocks, &mut output);

        let ContentBlock::ToolCall { arguments, .. } = &output.content[0] else {
            panic!("expected open tool call")
        };
        assert_eq!(*arguments, json!({ "path": "README.md" }));
        assert_eq!(output.content[1], completed_snapshot);
    }

    #[test]
    fn stop_reason_mapping() {
        assert_eq!(
            map_stop_reason("end_turn", None).unwrap().0,
            StopReason::Stop
        );
        assert_eq!(
            map_stop_reason("max_tokens", None).unwrap().0,
            StopReason::Length
        );
        assert_eq!(
            map_stop_reason("tool_use", None).unwrap().0,
            StopReason::ToolUse
        );
        let (reason, message) =
            map_stop_reason("refusal", Some(&json!({ "explanation": "no" }))).unwrap();
        assert_eq!(reason, StopReason::Error);
        assert_eq!(message.as_deref(), Some("no"));
        assert!(map_stop_reason("mystery", None).is_err());
    }
}
