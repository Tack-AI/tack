//! Google Generative AI (Gemini) adapter. Port of `google-generative-ai.ts`
//! and `google-shared.ts`, over raw HTTP (`streamGenerateContent?alt=sse`)
//! instead of the SDK.
//!
//! MVP cut vs TS: no tool-search modes. Strict tool sampling follows upstream
//! `supportsGoogleStrictToolSampling` (compat override, else Gemini 3+ by ID),
//! including the `VALIDATED` function-calling mode.

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::api::fail;
use crate::provider::StreamOptions;
use crate::stream::{AssistantMessageEvent, AssistantMessageEventSender};
use crate::transform::transform_messages;
use crate::types::{
    AssistantMessage, ContentBlock, Context, InputContentBlock, Message, Model, StopReason,
    ThinkingBudgets, ThinkingLevel, ToolDefinition, UserContent, calculate_cost,
};

const TACK_USER_AGENT: &str = concat!("tack/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug, Default)]
pub struct GoogleGenerativeAiProvider;

impl crate::provider::Provider for GoogleGenerativeAiProvider {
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

// ---------------------------------------------------------------------------
// Message conversion (google-shared convertMessages)
// ---------------------------------------------------------------------------

fn gemini_major_version(model_id: &str) -> Option<u32> {
    let id = model_id.to_lowercase();
    // Hosts may prefix catalog ids (for example randomprefix-gemini-4-argon).
    // Match the same unanchored gemini(?:-live)?-(\d+) form as TS.
    for (index, _) in id.match_indices("gemini") {
        let candidate = &id[index..];
        let rest = candidate
            .strip_prefix("gemini-live-")
            .or_else(|| candidate.strip_prefix("gemini-"));
        let Some(rest) = rest else {
            continue;
        };
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(major) = digits.parse()
            && !digits.is_empty()
        {
            return Some(major);
        }
    }
    None
}

#[derive(Clone, Copy, Debug, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum GoogleThinkingConfig {
    Level,
    Budget,
}

/// Compatibility overrides for the Google APIs (`GoogleCompat` in TS).
/// Unknown fields are ignored.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct GoogleCompat {
    /// Overrides the Gemini-version detection for strict tool sampling
    /// (upstream #12321), including models served under unversioned IDs.
    supports_strict_mode: Option<bool>,
    /// Selects `thinkingConfig.thinkingLevel` or token-based `thinkingBudget`.
    thinking_config: Option<GoogleThinkingConfig>,
    /// Whether function calls and responses carry the tool-call ID.
    requires_tool_call_id: Option<bool>,
}

fn google_compat(model: &Model) -> GoogleCompat {
    model
        .compat
        .as_ref()
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

/// Upstream `supportsGoogleStrictToolSampling`: explicit compat wins, else
/// Gemini 3+ (by unanchored ID match, so `vendor-gemini-4-argon` counts).
fn supports_google_strict_tool_sampling(model: &Model) -> bool {
    google_compat(model)
        .supports_strict_mode
        .unwrap_or_else(|| gemini_major_version(&model.id).is_some_and(|major| major >= 3))
}

fn requires_tool_call_id(model: &Model) -> bool {
    google_compat(model)
        .requires_tool_call_id
        .unwrap_or_else(|| {
            model.id.starts_with("claude-")
                || model.id.starts_with("gpt-oss-")
                || gemini_major_version(&model.id).is_some_and(|version| version >= 3)
        })
}

fn supports_multimodal_function_response(model_id: &str) -> bool {
    gemini_major_version(model_id).is_none_or(|v| v >= 3)
}

fn is_valid_thought_signature(signature: &str) -> bool {
    !signature.is_empty()
        && signature.len().is_multiple_of(4)
        && signature.chars().all(|c| {
            c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '-' || c == '_' || c == '='
        })
}

pub(crate) fn convert_messages(model: &Model, context: &Context) -> Vec<Value> {
    let needs_id = requires_tool_call_id(model);
    let normalize_tool_call_id = |id: &str| -> String {
        if !needs_id {
            return id.to_string();
        }
        id.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .take(64)
            .collect()
    };
    let transformed = transform_messages(
        context.messages.as_slice(),
        model,
        Some(&normalize_tool_call_id),
    );

    let mut contents: Vec<Value> = Vec::new();

    for msg in &transformed {
        match msg {
            Message::User(u) => match &u.content {
                UserContent::Text(text) => {
                    contents.push(json!({ "role": "user", "parts": [{ "text": text }] }));
                }
                UserContent::Blocks(blocks) => {
                    let parts: Vec<Value> = blocks
                        .iter()
                        .map(|b| match b {
                            InputContentBlock::Text { text, .. } => json!({ "text": text }),
                            InputContentBlock::Image { data, mime_type } => json!({
                                "inlineData": { "mimeType": mime_type, "data": data },
                            }),
                        })
                        .collect();
                    if parts.is_empty() {
                        continue;
                    }
                    contents.push(json!({ "role": "user", "parts": parts }));
                }
            },
            Message::Assistant(a) => {
                let mut parts: Vec<Value> = Vec::new();
                let is_same = a.provider == model.provider && a.model == model.id;
                let sig = |s: &Option<String>| -> Option<String> {
                    s.as_ref()
                        .filter(|sig| is_same && is_valid_thought_signature(sig))
                        .cloned()
                };

                for block in &a.content {
                    match block {
                        ContentBlock::Text {
                            text,
                            text_signature,
                        } => {
                            let signature = sig(text_signature);
                            // Keep empty text only when it carries a signature.
                            if text.trim().is_empty() && signature.is_none() {
                                continue;
                            }
                            let mut part = json!({ "text": text });
                            if let Some(s) = signature {
                                part["thoughtSignature"] = json!(s);
                            }
                            parts.push(part);
                        }
                        ContentBlock::Thinking {
                            thinking,
                            thinking_signature,
                            ..
                        } => {
                            if is_same {
                                let signature = sig(thinking_signature);
                                if thinking.trim().is_empty() && signature.is_none() {
                                    continue;
                                }
                                let mut part = json!({ "thought": true, "text": thinking });
                                if let Some(s) = signature {
                                    part["thoughtSignature"] = json!(s);
                                }
                                parts.push(part);
                            } else if !thinking.trim().is_empty() {
                                parts.push(json!({ "text": thinking }));
                            }
                        }
                        ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                            thought_signature,
                            ..
                        } => {
                            let signature = sig(thought_signature);
                            let mut call = json!({ "name": name, "args": arguments });
                            if needs_id {
                                call["id"] = json!(id);
                            }
                            let mut part = json!({ "functionCall": call });
                            if let Some(s) = signature {
                                part["thoughtSignature"] = json!(s);
                            }
                            parts.push(part);
                        }
                        ContentBlock::Image { .. } => {}
                    }
                }
                if parts.is_empty() {
                    continue;
                }
                contents.push(json!({ "role": "model", "parts": parts }));
            }
            Message::ToolResult(t) => {
                let text_result: String = t
                    .content
                    .iter()
                    .filter_map(|c| match c {
                        InputContentBlock::Text { text, .. } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let images: Vec<&InputContentBlock> = if model.supports_images() {
                    t.content
                        .iter()
                        .filter(|c| matches!(c, InputContentBlock::Image { .. }))
                        .collect()
                } else {
                    Vec::new()
                };
                let response_value = if !text_result.is_empty() {
                    text_result
                } else if !images.is_empty() {
                    "(see attached image)".to_string()
                } else {
                    String::new()
                };
                let multimodal = supports_multimodal_function_response(&model.id);

                // functionResponse: { name, response: { output|error }, parts?, id? }
                // (TS google-shared convertMessages) — the output/error payload
                // is nested under a `response` key, not flat in functionResponse.
                let mut function_response = serde_json::Map::new();
                function_response.insert("name".into(), json!(t.tool_name));
                let payload = if t.is_error {
                    json!({ "error": response_value })
                } else {
                    json!({ "output": response_value })
                };
                function_response.insert("response".into(), payload);
                if !images.is_empty() && multimodal {
                    let image_parts: Vec<Value> = images
                        .iter()
                        .map(|b| match b {
                            InputContentBlock::Image { data, mime_type } => json!({
                                "inlineData": { "mimeType": mime_type, "data": data },
                            }),
                            _ => unreachable!(),
                        })
                        .collect();
                    function_response.insert("parts".into(), Value::Array(image_parts));
                }
                if needs_id {
                    function_response.insert("id".into(), json!(t.tool_call_id));
                }

                let part = json!({ "functionResponse": Value::Object(function_response) });
                // Merge consecutive function responses into one user turn.
                let merged = match contents.last_mut() {
                    Some(last)
                        if last["role"] == "user"
                            && last["parts"].as_array().is_some_and(|parts| {
                                parts.iter().any(|p| p.get("functionResponse").is_some())
                            }) =>
                    {
                        last["parts"]
                            .as_array_mut()
                            .expect("parts array")
                            .push(part.clone());
                        true
                    }
                    _ => false,
                };
                if !merged {
                    contents.push(json!({ "role": "user", "parts": [part] }));
                }

                if !images.is_empty() && !multimodal {
                    let mut parts = vec![json!({ "text": "Tool result image:" })];
                    for image in images {
                        if let InputContentBlock::Image { data, mime_type } = image {
                            parts.push(json!({
                                "inlineData": { "mimeType": mime_type, "data": data },
                            }));
                        }
                    }
                    contents.push(json!({ "role": "user", "parts": parts }));
                }
            }
            // The caller collapses transcripts before building the Context;
            // skip system messages defensively.
            Message::System(_) => {}
        }
    }

    contents
}

const JSON_SCHEMA_META_DECLARATIONS: &[&str] = &[
    "$schema",
    "$id",
    "$anchor",
    "$dynamicAnchor",
    "$vocabulary",
    "$comment",
    "$defs",
    "definitions",
];

fn sanitize_for_openapi(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => map
            .iter()
            .filter(|(k, _)| !JSON_SCHEMA_META_DECLARATIONS.contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), sanitize_for_openapi(v)))
            .collect(),
        Value::Array(arr) => Value::Array(arr.iter().map(sanitize_for_openapi).collect()),
        other => other.clone(),
    }
}

fn convert_tools(tools: &[ToolDefinition], supports_strict: bool) -> Result<Value, String> {
    let mut declarations = Vec::with_capacity(tools.len());
    for tool in tools {
        // Gemini enforces required parameters in VALIDATED mode, so a tool
        // that opted into strict sampling must ship the strict schema
        // (upstream `getJsonSchemaToolParameters(tool, strict)`).
        let strict =
            crate::constrained_sampling::resolve_json_schema_strict(tool, supports_strict)?
                == Some(true);
        let parameters = if strict {
            crate::constrained_sampling::make_strict_json_schema(&tool.parameters)
                .map_err(|e| format!("Tool \"{}\": {e}", tool.name))?
        } else {
            sanitize_for_openapi(&tool.parameters)
        };
        declarations.push(json!({
            "name": tool.name,
            "description": tool.description,
            "parametersJsonSchema": parameters,
        }));
    }
    Ok(json!([{ "functionDeclarations": declarations }]))
}

/// Upstream `resolveGoogleFunctionCallingMode`: `VALIDATED` whenever a tool
/// uses strict constrained sampling, so the model must conform to the schema.
fn resolve_google_function_calling_mode(
    tools: &[ToolDefinition],
    supports_strict: bool,
    choice: Option<crate::provider::ToolChoice>,
) -> Result<Option<&'static str>, String> {
    let mut use_strict = false;
    for tool in tools {
        if crate::constrained_sampling::resolve_json_schema_strict(tool, supports_strict)?
            == Some(true)
        {
            use_strict = true;
            break;
        }
    }
    Ok(match choice {
        Some(crate::provider::ToolChoice::None) => Some("NONE"),
        Some(crate::provider::ToolChoice::Auto) => {
            Some(if use_strict { "VALIDATED" } else { "AUTO" })
        }
        None => use_strict.then_some("VALIDATED"),
    })
}

// ---------------------------------------------------------------------------
// Thinking config
// ---------------------------------------------------------------------------

fn is_gemini3_pro(model_id: &str) -> bool {
    let id = model_id.to_lowercase();
    id.contains("gemini-3") && id.contains("-pro")
}

fn is_gemini3_flash(model_id: &str) -> bool {
    let id = model_id.to_lowercase();
    (id.contains("gemini-3") && id.contains("-flash"))
        || id == "gemini-flash-latest"
        || id == "gemini-flash-lite-latest"
}

fn is_gemma4(model_id: &str) -> bool {
    model_id.to_lowercase().contains("gemma-4") || model_id.to_lowercase().contains("gemma4")
}

fn uses_google_thinking_level_by_id(model_id: &str) -> bool {
    is_gemini3_pro(model_id)
        || is_gemini3_flash(model_id)
        || gemini_major_version(model_id).is_some_and(|major| major >= 4)
        || is_gemma4(model_id)
}

/// Explicit compat selects the wire format even for an unversioned/aliased
/// ID. Without it, preserve the existing model-ID inference.
fn uses_google_thinking_level(model: &Model) -> bool {
    match google_compat(model).thinking_config {
        Some(GoogleThinkingConfig::Level) => true,
        Some(GoogleThinkingConfig::Budget) => false,
        None => uses_google_thinking_level_by_id(&model.id),
    }
}

const GOOGLE_THINKING_LEVELS: [Option<ThinkingLevel>; 7] = [
    None,
    Some(ThinkingLevel::Minimal),
    Some(ThinkingLevel::Low),
    Some(ThinkingLevel::Medium),
    Some(ThinkingLevel::High),
    Some(ThinkingLevel::Xhigh),
    Some(ThinkingLevel::Max),
];

fn thinking_level_key(level: Option<ThinkingLevel>) -> &'static str {
    level.map_or("off", |level| level.as_str())
}

fn google_level_supported(model: &Model, level: Option<ThinkingLevel>) -> bool {
    if !model.reasoning {
        return level.is_none();
    }
    let mapped = model
        .thinking_level_map
        .as_ref()
        .and_then(|map| map.get(thinking_level_key(level)));
    if mapped.is_some_and(Option::is_none) {
        return false;
    }
    if matches!(level, Some(ThinkingLevel::Xhigh | ThinkingLevel::Max)) {
        return mapped.is_some_and(Option::is_some);
    }
    true
}

/// Clamp to a model-supported logical level: search upward first so `off`
/// falls back to the lowest available effort, then downward as a last resort.
fn clamp_google_thinking_level(
    model: &Model,
    requested: Option<ThinkingLevel>,
) -> Option<ThinkingLevel> {
    if google_level_supported(model, requested) {
        return requested;
    }
    let requested_index = GOOGLE_THINKING_LEVELS
        .iter()
        .position(|level| *level == requested)
        .unwrap_or(0);
    GOOGLE_THINKING_LEVELS[requested_index..]
        .iter()
        .copied()
        .find(|level| google_level_supported(model, *level))
        .flatten()
        .or_else(|| {
            GOOGLE_THINKING_LEVELS[..requested_index]
                .iter()
                .rev()
                .copied()
                .find(|level| google_level_supported(model, *level))
                .flatten()
        })
}

fn resolve_google_thinking_level(
    model: &Model,
    level: ThinkingLevel,
) -> Result<ThinkingLevel, String> {
    let mapped = model.thinking_level_value(level).and_then(Option::as_ref);
    let resolved = mapped
        .map(|value| value.to_lowercase())
        .unwrap_or_else(|| level.as_str().to_string());
    match resolved.as_str() {
        "minimal" => Ok(ThinkingLevel::Minimal),
        "low" => Ok(ThinkingLevel::Low),
        "medium" => Ok(ThinkingLevel::Medium),
        "high" => Ok(ThinkingLevel::High),
        _ => Err(format!(
            "Unsupported Google thinking level mapping for {}/{}: {} -> {}",
            model.provider,
            model.id,
            level.as_str(),
            mapped.map_or("undefined", String::as_str)
        )),
    }
}

fn google_api_level(level: ThinkingLevel) -> &'static str {
    match level {
        ThinkingLevel::Minimal => "MINIMAL",
        ThinkingLevel::Low => "LOW",
        ThinkingLevel::Medium => "MEDIUM",
        _ => "HIGH",
    }
}

fn disabled_thinking_config(model: &Model) -> Result<Value, String> {
    if !uses_google_thinking_level(model) {
        return Ok(json!({ "thinkingBudget": 0 }));
    }
    let fallback = clamp_google_thinking_level(model, None);
    let Some(level) = fallback else {
        return Ok(json!({ "thinkingBudget": 0 }));
    };
    let resolved = resolve_google_thinking_level(model, level)?;
    Ok(json!({ "thinkingLevel": google_api_level(resolved) }))
}

fn budget_for(model: &Model, level: ThinkingLevel, custom: Option<ThinkingBudgets>) -> i64 {
    if let Some(budgets) = custom {
        return budgets.for_level(level) as i64;
    }
    let id = model.id.as_str();
    let table = if id.contains("2.5-pro") {
        Some([128, 2048, 8192, 32768])
    } else if id.contains("2.5-flash-lite") {
        Some([512, 2048, 8192, 24576])
    } else if id.contains("2.5-flash") {
        Some([128, 2048, 8192, 24576])
    } else {
        None
    };
    match table {
        Some(t) => match level.clamped() {
            ThinkingLevel::Minimal => t[0],
            ThinkingLevel::Low => t[1],
            ThinkingLevel::Medium => t[2],
            _ => t[3],
        },
        None => -1, // dynamic
    }
}

pub(crate) fn build_params(
    model: &Model,
    context: &Context,
    options: &StreamOptions,
) -> Result<Value, String> {
    let contents = convert_messages(model, context);

    let mut params = json!({ "contents": contents });

    let mut config = json!({});
    if let Some(system_prompt) = &context.system_prompt {
        config["systemInstruction"] = json!(system_prompt);
    }
    if let Some(temperature) = options.temperature {
        config["temperature"] = json!(temperature);
    }
    let max_tokens = crate::simple_options::clamp_max_tokens_to_context(
        model,
        context,
        options.max_tokens.unwrap_or(model.max_tokens),
    );
    config["maxOutputTokens"] = json!(max_tokens);
    if !context.tools.is_empty() {
        let supports_strict = supports_google_strict_tool_sampling(model);
        config["tools"] = convert_tools(&context.tools, supports_strict)?;
        if let Some(mode) = resolve_google_function_calling_mode(
            &context.tools,
            supports_strict,
            options.tool_choice,
        )? {
            config["toolConfig"] = json!({
                "functionCallingConfig": { "mode": mode }
            });
        }
    }

    if model.reasoning {
        let clamped = options
            .reasoning
            .map(|requested| clamp_google_thinking_level(model, Some(requested)));
        match clamped {
            Some(Some(requested)) => {
                let resolved = resolve_google_thinking_level(model, requested)?;
                let mut thinking = json!({ "includeThoughts": true });
                if uses_google_thinking_level(model) {
                    thinking["thinkingLevel"] = json!(google_api_level(resolved));
                } else {
                    thinking["thinkingBudget"] =
                        json!(budget_for(model, resolved, options.thinking_budgets));
                }
                config["thinkingConfig"] = thinking;
            }
            Some(None) | None => {
                config["thinkingConfig"] = disabled_thinking_config(model)?;
            }
        }
    }

    params["generationConfig"] = config.clone();
    // The REST endpoint accepts config fields at top level of "generationConfig"
    // only for generation settings; system/tools/thinking live in the root.
    params
        .as_object_mut()
        .expect("params object")
        .remove("generationConfig");
    let root = params.as_object_mut().expect("params object");
    if let Some(obj) = config.as_object() {
        for (k, v) in obj {
            root.insert(k.clone(), v.clone());
        }
    }
    Ok(params)
}

pub(crate) fn map_stop_reason(reason: &str) -> StopReason {
    match reason {
        "STOP" => StopReason::Stop,
        "MAX_TOKENS" => StopReason::Length,
        _ => StopReason::Error,
    }
}

async fn run(
    model: Model,
    context: Context,
    options: StreamOptions,
    sender: AssistantMessageEventSender,
) {
    let base = model.base_url.trim().trim_end_matches('/');
    let url = if base.is_empty() {
        // TS: without an explicit baseUrl the genai SDK falls back to
        // GOOGLE_GEMINI_BASE_URL (then its built-in host) plus the default
        // v1beta version path.
        let host = std::env::var("GOOGLE_GEMINI_BASE_URL")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "https://generativelanguage.googleapis.com".to_string());
        format!(
            "{host}/v1beta/{}:streamGenerateContent?alt=sse",
            t_model(&model.id)
        )
    } else {
        // An explicit baseUrl is version-inclusive (TS sets apiVersion=""
        // so the SDK appends nothing).
        format!(
            "{base}/{}:streamGenerateContent?alt=sse",
            t_model(&model.id)
        )
    };
    let auth = match options.api_key.clone() {
        Some(key) => GoogleAuth::Header(key),
        None => {
            let mut output = AssistantMessage::pending(&model);
            fail!(
                output,
                sender,
                format!("No API key for provider: {}", model.provider),
                false
            );
        }
    };
    run_with_url(model, context, options, sender, url, auth).await;
}

/// How auth is attached to the request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GoogleAuth {
    /// `x-goog-api-key` header (Generative AI API and Vertex express mode —
    /// never a `?key=` query param: reqwest's error Display embeds the full
    /// URL and would leak the key into logs and in-band error events).
    Header(String),
    /// `Authorization: Bearer` (Vertex ADC OAuth2 access token).
    Bearer(String),
}

/// Shared runner for Google-protocol endpoints (Generative AI + Vertex).
pub(crate) async fn run_with_url(
    model: Model,
    context: Context,
    options: StreamOptions,
    sender: AssistantMessageEventSender,
    url: String,
    auth: GoogleAuth,
) {
    let cancel: CancellationToken = options.cancel.clone();
    let mut output = AssistantMessage::pending(&model);
    let mut coalescer = crate::api::DeltaCoalescer::new();

    let params = match build_params(&model, &context, &options) {
        Ok(params) => params,
        Err(error) => {
            coalescer.flush_into(&sender, &output);
            fail!(output, sender, error, false);
        }
    };

    let client = crate::api::http_client();
    let build_request = || {
        let mut request = client
            .post(&url)
            .header("content-type", "application/json")
            .header("user-agent", TACK_USER_AGENT);
        match &auth {
            GoogleAuth::Header(key) => request = request.header("x-goog-api-key", key),
            GoogleAuth::Bearer(token) => {
                request = request.header("authorization", format!("Bearer {token}"));
            }
        }
        if let Some(headers) = &model.headers {
            for (k, v) in headers {
                request = request.header(k, v);
            }
        }
        if let Some((name, value)) = crate::provider::opencode_session_header(&model, &options) {
            request = request.header(name, value);
        }
        for (k, v) in &options.headers {
            request = request.header(k, v);
        }
        request.body(params.to_string())
    };

    let response = match crate::api::send_with_retry(
        build_request,
        &cancel,
        &params,
        options.on_http_response.as_ref(),
    )
    .await
    {
        Ok(r) => r,
        Err(e) => {
            let aborted = cancel.is_cancelled() || e.is_aborted();
            coalescer.flush_into(&sender, &output);
            fail!(output, sender, format!("Google API error: {e}"), aborted);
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
    // Current open block: index + whether it's thinking.
    let mut current_block: Option<(usize, bool)> = None;
    let mut stream_error: Option<crate::api::ApiError> = None;
    let mut tool_call_counter = 0u64;

    loop {
        let chunk: Value = match sse.next_json("Google SSE chunk").await {
            Ok(Some(v)) => v,
            Ok(None) => break,
            Err(e) => {
                stream_error = Some(e);
                break;
            }
        };

        if output.response_id.is_none()
            && let Some(id) = chunk.get("responseId").and_then(Value::as_str)
        {
            output.response_id = Some(id.to_string());
        }

        let candidate = chunk
            .get("candidates")
            .and_then(Value::as_array)
            .and_then(|a| a.first());
        if let Some(parts) = candidate
            .and_then(|c| c.get("content"))
            .and_then(|c| c.get("parts"))
            .and_then(Value::as_array)
        {
            for part in parts {
                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    let is_thinking = part.get("thought").and_then(Value::as_bool) == Some(true);
                    let signature = part
                        .get("thoughtSignature")
                        .and_then(Value::as_str)
                        .map(str::to_string);

                    let needs_new = match current_block {
                        Some((_, thinking_now)) => thinking_now != is_thinking,
                        None => true,
                    };
                    if needs_new {
                        crate::api::close_current_block!(current_block, output, sender, coalescer);
                        let idx = output.content.len();
                        if is_thinking {
                            output.content.push(ContentBlock::Thinking {
                                thinking: String::new(),
                                thinking_signature: None,
                                redacted: None,
                            });
                            coalescer.push(
                                &sender,
                                &output,
                                AssistantMessageEvent::ThinkingStart {
                                    content_index: idx,
                                    partial: output.clone(),
                                },
                            );
                        } else {
                            output.content.push(ContentBlock::Text {
                                text: String::new(),
                                text_signature: None,
                            });
                            coalescer.push(
                                &sender,
                                &output,
                                AssistantMessageEvent::TextStart {
                                    content_index: idx,
                                    partial: output.clone(),
                                },
                            );
                        }
                        current_block = Some((idx, is_thinking));
                    }
                    let (idx, _) = current_block.expect("block just opened");
                    match output.content.get_mut(idx) {
                        Some(ContentBlock::Thinking {
                            thinking,
                            thinking_signature,
                            ..
                        }) => {
                            thinking.push_str(text);
                            if let Some(sig) = signature
                                && !sig.is_empty()
                            {
                                *thinking_signature = Some(sig);
                            }
                            if let Some(ev) = coalescer.offer(
                                crate::api::DeltaKind::Thinking,
                                idx,
                                text.to_string(),
                                &output,
                            ) {
                                let _ = sender.push(ev);
                            }
                        }
                        Some(ContentBlock::Text {
                            text: t,
                            text_signature,
                        }) => {
                            t.push_str(text);
                            if let Some(sig) = signature
                                && !sig.is_empty()
                            {
                                *text_signature = Some(sig);
                            }
                            if let Some(ev) = coalescer.offer(
                                crate::api::DeltaKind::Text,
                                idx,
                                text.to_string(),
                                &output,
                            ) {
                                let _ = sender.push(ev);
                            }
                        }
                        _ => {}
                    }
                }

                if let Some(call) = part.get("functionCall") {
                    crate::api::close_current_block!(current_block, output, sender, coalescer);
                    let provided_id = call.get("id").and_then(Value::as_str);
                    let duplicate = provided_id.is_some_and(|id| {
                        output.tool_calls().any(|(existing, _, _)| existing == id)
                    });
                    tool_call_counter += 1;
                    let name = call
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    // TS: `${name}_${Date.now()}_${++counter}` when the id is
                    // missing or a duplicate.
                    let id = match provided_id {
                        Some(id) if !duplicate => id.to_string(),
                        _ => format!("{name}_{}_{}", tack_ai_now_millis(), tool_call_counter),
                    };
                    let arguments = call.get("args").cloned().unwrap_or_else(|| json!({}));
                    let block = ContentBlock::ToolCall {
                        id,
                        name,
                        arguments: arguments.clone(),
                        arguments_error: None,
                        thought_signature: part
                            .get("thoughtSignature")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        namespace: None,
                    };
                    output.content.push(block);
                    let idx = output.content.len() - 1;
                    coalescer.push(
                        &sender,
                        &output,
                        AssistantMessageEvent::ToolCallStart {
                            content_index: idx,
                            partial: output.clone(),
                        },
                    );
                    // TS pushes a toolcall_delta with the full arguments JSON
                    // (Google delivers function calls atomically, not streamed).
                    coalescer.push(
                        &sender,
                        &output,
                        AssistantMessageEvent::ToolCallDelta {
                            content_index: idx,
                            delta: arguments.to_string(),
                            partial: output.clone(),
                        },
                    );
                    coalescer.push(
                        &sender,
                        &output,
                        AssistantMessageEvent::ToolCallEnd {
                            content_index: idx,
                            tool_call: output.content[idx].clone(),
                            partial: output.clone(),
                        },
                    );
                }
            }
        }

        if let Some(reason) = candidate
            .and_then(|c| c.get("finishReason"))
            .and_then(Value::as_str)
        {
            output.raw_stop_reason = Some(reason.to_string());
            output.stop_reason = map_stop_reason(reason);
            if output.has_tool_calls() && output.stop_reason == StopReason::Stop {
                output.stop_reason = StopReason::ToolUse;
            }
        }

        if let Some(usage) = chunk.get("usageMetadata") {
            let prompt = usage
                .get("promptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cached = usage
                .get("cachedContentTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let candidates = usage
                .get("candidatesTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let thoughts = usage
                .get("thoughtsTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            output.usage.input = prompt.saturating_sub(cached);
            output.usage.output = candidates + thoughts;
            output.usage.cache_read = cached;
            output.usage.cache_write = 0;
            output.usage.reasoning = Some(thoughts);
            output.usage.total_tokens = usage
                .get("totalTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(output.usage.input + output.usage.output + cached);
            calculate_cost(&model, &mut output.usage);
        }
    }

    crate::api::close_current_block!(current_block, output, sender, coalescer);

    if let Some(error) = stream_error {
        let aborted = cancel.is_cancelled() || error.is_aborted();
        coalescer.flush_into(&sender, &output);
        fail!(output, sender, error.to_string(), aborted);
    }
    if output.stop_reason == StopReason::Pending {
        coalescer.flush_into(&sender, &output);
        fail!(
            output,
            sender,
            "Google stream ended without a finish reason".to_string(),
            false
        );
    }
    if matches!(output.stop_reason, StopReason::Aborted | StopReason::Error) {
        let message = output
            .raw_stop_reason
            .clone()
            .map(|r| format!("Provider stopped with: {r}"))
            .or_else(|| output.error_message.clone())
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

fn tack_ai_now_millis() -> u64 {
    crate::types::now_millis()
}

/// TS genai SDK `tModel` (Gemini branch): resource-prefixed ids pass
/// through verbatim, bare ids get the `models/` prefix. Ids are
/// interpolated raw (no percent-encoding), matching the SDK.
pub(crate) fn t_model(id: &str) -> String {
    if id.starts_with("models/") || id.starts_with("tunedModels/") {
        id.to_string()
    } else {
        format!("models/{id}")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::types::ToolResultMessage;

    fn model(id: &str) -> Model {
        Model {
            rank: None,
            label: None,
            id: id.to_string(),
            name: id.to_string(),
            api: "google-generative-ai".to_string(),
            provider: "google".to_string(),
            base_url: "https://generativelanguage.googleapis.com".to_string(),
            reasoning: false,
            thinking_level_map: None,
            input: vec![crate::types::InputKind::Text],
            cost: crate::types::ModelCost::default(),
            context_window: 1_000_000,
            max_tokens: 8192,
            sampling_params: None,
            headers: None,
            compat: None,
        }
    }

    fn tool_result(id: &str, name: &str, text: &str, is_error: bool) -> Message {
        Message::ToolResult(ToolResultMessage {
            tool_call_id: id.to_string(),
            tool_name: name.to_string(),
            content: vec![InputContentBlock::text(text)],
            details: None,
            usage: None,
            is_error,
            timestamp: 1,
        })
    }

    /// Upstream `supportsGoogleStrictToolSampling` (#12321): Gemini 3+ by ID
    /// sends strict schemas and switches the calling mode to VALIDATED; a
    /// compat override covers models served under IDs without a version.
    #[test]
    fn strict_tools_follow_gemini_version_and_compat_override() {
        use crate::constrained_sampling::ConstrainedSampling;

        let tool = ToolDefinition {
            name: "read".to_string(),
            description: "read a file".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "offset": { "type": "integer" }
                },
                "required": ["path"]
            }),
            defer_loading: false,
            constrained_sampling: Some(ConstrainedSampling::JsonSchema {
                strict: Some("prefer".to_string()),
            }),
        };
        let context = Context {
            messages: vec![Message::user("Hello")],
            tools: vec![tool],
            ..Default::default()
        };

        // Gemini 3+ (even with a host prefix): strict schema + VALIDATED.
        let params = build_params(
            &model("vendor-gemini-4-argon"),
            &context,
            &StreamOptions {
                tool_choice: Some(crate::provider::ToolChoice::Auto),
                ..Default::default()
            },
        )
        .unwrap();
        let schema = &params["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"];
        assert_eq!(schema["additionalProperties"], json!(false));
        assert_eq!(schema["required"], json!(["offset", "path"]));
        assert_eq!(
            params["toolConfig"]["functionCallingConfig"]["mode"],
            json!("VALIDATED")
        );

        // Non-Gemini-3 without override: raw schema, plain AUTO.
        let params = build_params(
            &model("gemini-2.5-flash"),
            &context,
            &StreamOptions {
                tool_choice: Some(crate::provider::ToolChoice::Auto),
                ..Default::default()
            },
        )
        .unwrap();
        let schema = &params["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"];
        assert!(schema.get("additionalProperties").is_none());
        assert_eq!(
            params["toolConfig"]["functionCallingConfig"]["mode"],
            json!("AUTO")
        );

        // The override turns strict sampling on for an unversioned ID.
        let mut unversioned = model("my-gemini-pro");
        unversioned.compat = Some(json!({ "supportsStrictMode": true }));
        let params = build_params(&unversioned, &context, &StreamOptions::default()).unwrap();
        assert_eq!(
            params["toolConfig"]["functionCallingConfig"]["mode"],
            json!("VALIDATED")
        );

        // …and off for a Gemini 3+ ID.
        let mut strict_off = model("gemini-3.8-flash");
        strict_off.compat = Some(json!({ "supportsStrictMode": false }));
        let params = build_params(&strict_off, &context, &StreamOptions::default()).unwrap();
        assert!(params.get("toolConfig").is_none());
    }

    /// TS genai SDK `tModel` (Gemini branch): bare ids get `models/`,
    /// resource-prefixed ids pass through verbatim.
    #[test]
    fn t_model_prefixes_bare_ids() {
        assert_eq!(t_model("gemini-2.5-flash"), "models/gemini-2.5-flash");
        assert_eq!(
            t_model("models/gemini-2.5-flash"),
            "models/gemini-2.5-flash"
        );
        assert_eq!(t_model("tunedModels/x"), "tunedModels/x");
    }

    #[test]
    fn gemini_major_version_is_unanchored() {
        assert_eq!(gemini_major_version("gemini-3.8-flash"), Some(3));
        assert_eq!(gemini_major_version("randomprefix-gemini-4-argon"), Some(4));
        assert_eq!(
            gemini_major_version("vendor/GEMINI-LIVE-10-preview"),
            Some(10)
        );
        assert_eq!(gemini_major_version("randomprefix-gemini-pro"), None);
        assert_eq!(gemini_major_version("not-gemini"), None);
    }

    #[test]
    fn gemini4_uses_thinking_level_instead_of_budget() {
        let mut model = model("randomprefix-gemini-4-argon");
        model.reasoning = true;
        model.thinking_level_map = Some(std::collections::BTreeMap::from([("off".into(), None)]));
        let context = Context {
            messages: vec![Message::user("Hello")],
            ..Default::default()
        };
        let params = build_params(
            &model,
            &context,
            &StreamOptions {
                reasoning: Some(ThinkingLevel::Medium),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            params["thinkingConfig"],
            json!({ "includeThoughts": true, "thinkingLevel": "MEDIUM" })
        );
        assert!(params["thinkingConfig"].get("thinkingBudget").is_none());

        let disabled = build_params(&model, &context, &StreamOptions::default()).unwrap();
        assert_eq!(
            disabled["thinkingConfig"],
            json!({ "thinkingLevel": "MINIMAL" })
        );
        assert!(disabled["thinkingConfig"].get("thinkingBudget").is_none());
    }

    #[test]
    fn explicit_thinking_config_and_tool_call_id_compat_override_model_ids() {
        let context = Context {
            messages: vec![Message::user("Hello")],
            ..Default::default()
        };
        let mut helium = model("gemini-helium");
        helium.reasoning = true;
        helium.compat = Some(json!({ "thinkingConfig": "level" }));
        let level = build_params(
            &helium,
            &context,
            &StreamOptions {
                reasoning: Some(ThinkingLevel::Minimal),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            level["thinkingConfig"],
            json!({ "includeThoughts": true, "thinkingLevel": "MINIMAL" })
        );
        assert!(level["thinkingConfig"].get("thinkingBudget").is_none());

        let mut argon = model("gemini-4-argon");
        argon.reasoning = true;
        argon.compat = Some(json!({ "thinkingConfig": "budget" }));
        let budget = build_params(
            &argon,
            &context,
            &StreamOptions {
                reasoning: Some(ThinkingLevel::High),
                thinking_budgets: Some(ThinkingBudgets {
                    minimal: 1,
                    low: 2,
                    medium: 3,
                    high: 1234,
                }),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            budget["thinkingConfig"],
            json!({ "includeThoughts": true, "thinkingBudget": 1234 })
        );
        assert!(budget["thinkingConfig"].get("thinkingLevel").is_none());

        let tool_context = Context {
            messages: vec![tool_result("call:1", "read", "done", false)],
            ..Default::default()
        };
        helium.compat = Some(json!({ "requiresToolCallId": true }));
        let contents = convert_messages(&helium, &tool_context);
        assert_eq!(
            contents[0]["parts"][0]["functionResponse"]["id"],
            json!("call:1")
        );
        let mut gemini3 = model("gemini-3-pro");
        gemini3.compat = Some(json!({ "requiresToolCallId": false }));
        let contents = convert_messages(&gemini3, &tool_context);
        assert!(
            contents[0]["parts"][0]["functionResponse"]
                .get("id")
                .is_none()
        );
    }

    #[test]
    fn google_thinking_level_map_clamps_to_supported_levels() {
        let context = Context {
            messages: vec![Message::user("Hello")],
            ..Default::default()
        };
        let map = std::collections::BTreeMap::from([
            ("off".into(), None),
            ("minimal".into(), None),
            ("low".into(), Some("low".into())),
            ("medium".into(), Some("MEDIUM".into())),
            ("high".into(), Some("high".into())),
            ("xhigh".into(), None),
            ("max".into(), None),
        ]);

        let mut flash = model("gemini-3.8-flash");
        flash.reasoning = true;
        flash.thinking_level_map = Some(map.clone());
        let disabled = build_params(&flash, &context, &StreamOptions::default()).unwrap();
        assert_eq!(
            disabled["thinkingConfig"],
            json!({ "thinkingLevel": "LOW" })
        );

        let mut pro = model("gemini-3.1-pro-preview");
        pro.reasoning = true;
        pro.thinking_level_map = Some(map);
        let medium = build_params(
            &pro,
            &context,
            &StreamOptions {
                reasoning: Some(ThinkingLevel::Medium),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            medium["thinkingConfig"],
            json!({ "includeThoughts": true, "thinkingLevel": "MEDIUM" })
        );

        let mut gemini2 = model("gemini-2.5-flash");
        gemini2.reasoning = true;
        let disabled = build_params(&gemini2, &context, &StreamOptions::default()).unwrap();
        assert_eq!(disabled["thinkingConfig"], json!({ "thinkingBudget": 0 }));
    }

    #[test]
    fn google_thinking_level_map_rejects_unknown_values() {
        let mut model = model("gemini-3.8-flash");
        model.reasoning = true;
        model.thinking_level_map = Some(std::collections::BTreeMap::from([(
            "medium".into(),
            Some("extreme".into()),
        )]));
        let error = build_params(
            &model,
            &Context::default(),
            &StreamOptions {
                reasoning: Some(ThinkingLevel::Medium),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(error.contains("medium -> extreme"), "{error}");
    }

    /// Regression: the output/error payload must be nested under a `response`
    /// key inside functionResponse (TS google-shared convertMessages), not
    /// flat alongside `name`.
    #[test]
    fn tool_result_payload_nests_under_response_key() {
        let context = Context {
            system_prompt: None,
            messages: vec![tool_result("call1", "read", "file contents", false)],
            tools: vec![],
        };
        let contents = convert_messages(&model("gemini-2.5-flash"), &context);
        let fr = &contents[0]["parts"][0]["functionResponse"];
        assert_eq!(fr["name"], "read");
        assert_eq!(fr["response"], json!({ "output": "file contents" }));
        assert!(fr.get("output").is_none(), "output must not be flat: {fr}");
        assert!(fr.get("id").is_none(), "gemini 2.x needs no id: {fr}");

        let context = Context {
            system_prompt: None,
            messages: vec![tool_result("call1", "read", "boom", true)],
            tools: vec![],
        };
        let contents = convert_messages(&model("gemini-2.5-flash"), &context);
        let fr = &contents[0]["parts"][0]["functionResponse"];
        assert_eq!(fr["response"], json!({ "error": "boom" }));
    }

    #[test]
    fn consecutive_tool_results_merge_and_gemini3_carries_id() {
        let context = Context {
            system_prompt: None,
            messages: vec![
                tool_result("id1", "read", "one", false),
                tool_result("id2", "read", "two", false),
            ],
            tools: vec![],
        };
        let contents = convert_messages(&model("gemini-3-pro"), &context);
        assert_eq!(contents.len(), 1);
        let parts = contents[0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0]["functionResponse"]["id"], "id1");
        assert_eq!(parts[1]["functionResponse"]["id"], "id2");
        assert_eq!(
            parts[0]["functionResponse"]["response"],
            json!({ "output": "one" })
        );
    }

    #[test]
    fn prefixed_gemini4_tool_results_carry_ids() {
        let context = Context {
            messages: vec![tool_result("call:4", "read", "done", false)],
            ..Default::default()
        };
        let contents = convert_messages(&model("randomprefix-gemini-4-argon"), &context);
        let response = &contents[0]["parts"][0]["functionResponse"];
        assert_eq!(response["id"], "call:4");
    }

    #[test]
    fn url_safe_base64_thought_signature_survives_same_model_replay() {
        let model = model("gemini-3-pro");
        let signature = "AY89a18tFAnVDb0ig_7rIyoV";
        let mut assistant = AssistantMessage::pending(&model);
        assistant.stop_reason = StopReason::ToolUse;
        assistant.content = vec![ContentBlock::ToolCall {
            id: "call_1".to_string(),
            name: "read".to_string(),
            arguments: json!({ "path": "a.rs" }),
            arguments_error: None,
            thought_signature: Some(signature.to_string()),
            namespace: None,
        }];
        let context = Context {
            messages: vec![
                Message::user("read a file"),
                Message::Assistant(assistant),
                tool_result("call_1", "read", "done", false),
            ],
            ..Default::default()
        };

        let contents = convert_messages(&model, &context);
        let model_turn = contents
            .iter()
            .find(|content| content["role"] == "model")
            .unwrap();
        assert_eq!(model_turn["parts"][0]["thoughtSignature"], json!(signature));
        // The existing length rule still rejects unpadded signatures whose
        // length is not a multiple of four.
        assert!(!is_valid_thought_signature("AY89a18tFAnVDb0ig_7rIyo"));
    }

    #[test]
    fn sanitize_strips_meta_declarations_recursively() {
        let schema = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "properties": { "x": { "$defs": {}, "type": "string" } },
        });
        let sanitized = sanitize_for_openapi(&schema);
        assert!(sanitized.get("$schema").is_none());
        assert!(sanitized["properties"]["x"].get("$defs").is_none());
    }
}
