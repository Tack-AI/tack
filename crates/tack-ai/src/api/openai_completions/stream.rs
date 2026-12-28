use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::compat::{
    REASONING_FIELDS, append_openai_reasoning_detail, encode_opaque_signature, get_compat,
    parse_openai_reasoning_detail,
};
use super::params::{
    build_params, grammar_constraint_map, has_auth_header, resolve_cache_retention,
};
use crate::api::fail;
use crate::provider::{CacheRetention, StreamOptions};
use crate::stream::{AssistantMessageEvent, AssistantMessageEventSender};
use crate::streaming_json::ToolCallArgumentsStream;
use crate::types::{AssistantMessage, ContentBlock, Context, Model, StopReason, calculate_cost};

const TACK_USER_AGENT: &str = concat!("tack/", env!("CARGO_PKG_VERSION"));

fn parse_chunk_usage(raw: &Value, model: &Model) -> crate::types::Usage {
    let prompt_tokens = raw
        .get("prompt_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let details = raw.get("prompt_tokens_details");
    let cache_read = details
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
        .or_else(|| raw.get("prompt_cache_hit_tokens").and_then(Value::as_u64))
        .or_else(|| raw.get("cached_tokens").and_then(Value::as_u64))
        .unwrap_or(0);
    let cache_write = details
        .and_then(|d| d.get("cache_write_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let input = prompt_tokens.saturating_sub(cache_read + cache_write);
    let output = raw
        .get("completion_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning = raw
        .get("completion_tokens_details")
        .and_then(|d| d.get("reasoning_tokens"))
        .and_then(Value::as_u64)
        // Copilot emits top-level usage.reasoning_tokens. Match TS's `||`
        // fallback when the nested count is absent or zero.
        .filter(|tokens| *tokens != 0)
        .or_else(|| raw.get("reasoning_tokens").and_then(Value::as_u64))
        .unwrap_or(0);

    let mut usage = crate::types::Usage {
        input,
        output,
        cache_read,
        cache_write,
        cache_write_1h: None,
        reasoning: Some(reasoning),
        total_tokens: input + output + cache_read + cache_write,
        cost: Default::default(),
    };
    calculate_cost(model, &mut usage);
    usage
}

fn request_base_url(model: &Model) -> Result<String, String> {
    if matches!(model.provider.as_str(), "azure" | "azure-openai-responses") {
        crate::api::openai_responses::resolve_azure_base_url(model)
    } else {
        Ok(model.base_url.trim_end_matches('/').to_string())
    }
}

fn request_params(
    model: &Model,
    context: &Context,
    options: &StreamOptions,
    compat: &super::compat::ResolvedCompat,
    retention: crate::provider::CacheRetention,
) -> Value {
    let mut params = build_params(model, context, options, compat, retention);
    if matches!(model.provider.as_str(), "azure" | "azure-openai-responses") {
        // Only the wire payload changes: AssistantMessage::pending continues
        // to use the catalog model id and provider.
        params["model"] = json!(crate::api::openai_responses::resolve_azure_deployment_name(
            model
        ));
    }
    params
}

fn map_stop_reason(reason: &str) -> (StopReason, Option<String>) {
    match reason {
        "stop" | "end" => (StopReason::Stop, None),
        "length" => (StopReason::Length, None),
        "function_call" | "tool_calls" => (StopReason::ToolUse, None),
        other => (
            StopReason::Error,
            Some(format!("Provider finish_reason: {other}")),
        ),
    }
}

/// Record OpenRouter's upstream finish reason without changing the mapped
/// OpenAI stop reason. Kept separate from the raw wire reason for diagnostics.
fn apply_openrouter_native_finish_reason(
    output: &mut AssistantMessage,
    finish_reason: &str,
    native_reason: &str,
) {
    if native_reason == finish_reason {
        return;
    }
    output.raw_stop_reason = Some(format!("{finish_reason}.{native_reason}"));
    if output.stop_reason == StopReason::Error
        && let Some(error) = &mut output.error_message
    {
        error.push_str(&format!(" (native_finish_reason: {native_reason})"));
    }
}

/// OpenRouter maps Gemini's transient MALFORMED_RESPONSE to `stop` after
/// reasoning has streamed. Only that exact native reason turns a turn with no
/// visible text or tool call into the retryable empty-response error; all
/// other clean or unknown native stops remain untouched.
fn flag_openrouter_empty_stop(output: &mut AssistantMessage, native_reason: &str) {
    if output.stop_reason != StopReason::Stop
        || !native_reason.eq_ignore_ascii_case("malformed_response")
    {
        return;
    }
    let has_visible_output = output.content.iter().any(|block| match block {
        ContentBlock::ToolCall { .. } => true,
        ContentBlock::Text { text, .. } => !text.trim().is_empty(),
        _ => false,
    });
    if has_visible_output {
        return;
    }
    output.stop_reason = StopReason::Error;
    output.error_message = Some(format!(
        "OpenRouter returned an empty response (native_finish_reason: {native_reason})"
    ));
}

/// Streaming tool-call bookkeeping (by stream index and by id).
#[derive(Debug)]
struct ToolCallState {
    /// Position in `output.content`.
    content_pos: usize,
    partial_args: ToolCallArgumentsStream,
    /// Grammar tool: the single string property the raw input maps to, and
    /// the input_json re-packager (TS GrammarToolInputJsonBuffer).
    grammar_property: Option<String>,
    grammar_buffer: crate::constrained_sampling::GrammarToolInputJsonBuffer,
}

impl ToolCallState {
    fn new(content_pos: usize) -> Self {
        ToolCallState {
            content_pos,
            partial_args: ToolCallArgumentsStream::new(),
            grammar_property: None,
            grammar_buffer: Default::default(),
        }
    }

    fn finish_arguments(&mut self) -> (Value, Option<String>) {
        match &self.grammar_property {
            // Grammar input is plain text, never JSON to preview or strictly
            // finish. Re-package the untouched raw text.
            Some(property) => (json!({ property: self.partial_args.text() }), None),
            None => self.partial_args.finish(),
        }
    }
}

pub(crate) async fn run(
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

    let compat = get_compat(&model);
    let grammar_properties = grammar_constraint_map(&context, &compat)
        .into_iter()
        .map(|(name, g)| (name, g.input_property))
        .collect::<std::collections::HashMap<_, _>>();
    let retention = resolve_cache_retention(&options);
    let params = request_params(&model, &context, &options, &compat, retention);

    // Azure's provider wrapper resolves its per-user Foundry endpoint lazily,
    // so configuration failures arrive as terminal stream errors.
    let base_url = match request_base_url(&model) {
        Ok(url) => url,
        Err(e) => fail!(output, sender, e, false),
    };

    // --- request ---
    let client = crate::api::http_client();
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));

    let build_request = || {
        let mut request = client
            .post(&url)
            .header("content-type", "application/json")
            .header("user-agent", TACK_USER_AGENT);
        if let Some(key) = &api_key {
            request = request.header("authorization", format!("Bearer {key}"));
        }
        if let Some(headers) = &model.headers {
            for (k, v) in headers {
                request = request.header(k, v);
            }
        }
        if compat.send_session_affinity_headers
            && retention != CacheRetention::None
            && let Some(session_id) = &options.session_id
        {
            if compat.session_affinity_format == "openrouter" {
                if !crate::provider::has_header(&options.headers, "x-session-id") {
                    request = request.header("x-session-id", session_id);
                }
            } else {
                if compat.session_affinity_format == "openai"
                    && !crate::provider::has_header(&options.headers, "session_id")
                {
                    request = request.header("session_id", session_id);
                }
                if !crate::provider::has_header(&options.headers, "x-client-request-id") {
                    request = request.header("x-client-request-id", session_id);
                }
                if !crate::provider::has_header(&options.headers, "x-session-affinity") {
                    request = request.header("x-session-affinity", session_id);
                }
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
            fail!(
                output,
                sender,
                format!("OpenAI-compatible API error: {e}"),
                aborted,
            );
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
    let mut tool_calls_by_index: std::collections::HashMap<u64, ToolCallState> =
        std::collections::HashMap::new();
    let mut tool_calls_by_id: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new(); // id -> content_pos
    // Providers that omit both index and id still need their raw final text
    // retained for strict validation (normally such calls arrive in one delta).
    let mut unindexed_tool_args: std::collections::HashMap<usize, ToolCallArgumentsStream> =
        std::collections::HashMap::new();
    let mut has_finish_reason = false;
    let is_openrouter = model.provider == "openrouter" || model.base_url.contains("openrouter.ai");
    // Kept across chunks so a trailing finish chunk without the extension
    // cannot erase the native reason recorded by an earlier chunk.
    let mut native_finish_reason: Option<String> = None;
    let mut stream_error: Option<crate::api::ApiError> = None;
    // `reasoning_details` are replay metadata, not user-visible deltas. Keep
    // them in memory during streaming and serialize once when the stream
    // settles (TS streamedReasoningDetails).
    let mut streamed_reasoning_details: Vec<Value> = Vec::new();
    // GitHub Copilot sends one opaque reasoning value per segment; like its
    // VS Code client, the latest one is replayed with the concatenated text
    // (upstream #12418).
    let mut streamed_reasoning_field: Option<String> = None;
    let mut streamed_reasoning_opaque: Option<String> = None;

    loop {
        let chunk: Value = match sse.next_json("OpenAI SSE chunk").await {
            Ok(Some(v)) => v,
            Ok(None) => break,
            Err(e) => {
                stream_error = Some(e);
                break;
            }
        };

        if let Some(id) = chunk.get("id").and_then(Value::as_str)
            && output.response_id.is_none()
        {
            output.response_id = Some(id.to_string());
        }
        if let Some(m) = chunk.get("model").and_then(Value::as_str)
            && !m.is_empty()
            && m != model.id
            && output.response_model.is_none()
        {
            output.response_model = Some(m.to_string());
        }
        if let Some(usage) = chunk.get("usage")
            && !usage.is_null()
        {
            output.usage = parse_chunk_usage(usage, &model);
        }

        let Some(choice) = chunk
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
        else {
            continue;
        };

        // Some providers (e.g. Moonshot) return usage in choice.usage.
        if (chunk.get("usage").is_none() || chunk.get("usage").is_some_and(Value::is_null))
            && let Some(usage) = choice.get("usage")
            && !usage.is_null()
        {
            output.usage = parse_chunk_usage(usage, &model);
        }

        if is_openrouter
            && let Some(native) = choice
                .get("native_finish_reason")
                .and_then(Value::as_str)
                .filter(|reason| !reason.is_empty())
        {
            native_finish_reason = Some(native.to_string());
        }

        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            output.raw_stop_reason = Some(reason.to_string());
            let (stop_reason, error_message) = map_stop_reason(reason);
            output.stop_reason = stop_reason;
            output.error_message = error_message;
            if let Some(native) = native_finish_reason.as_deref() {
                apply_openrouter_native_finish_reason(&mut output, reason, native);
            }
            has_finish_reason = true;
        }

        let Some(delta) = choice.get("delta") else {
            continue;
        };

        // Text content.
        if let Some(content) = delta.get("content").and_then(Value::as_str)
            && !content.is_empty()
        {
            // Start a text block if the last content block isn't text.
            let pos = match output.content.last() {
                Some(ContentBlock::Text { .. }) => output.content.len() - 1,
                _ => {
                    output.content.push(ContentBlock::Text {
                        text: String::new(),
                        text_signature: None,
                    });
                    let pos = output.content.len() - 1;
                    coalescer.push(
                        &sender,
                        &output,
                        AssistantMessageEvent::TextStart {
                            content_index: pos,
                            partial: output.clone(),
                        },
                    );
                    pos
                }
            };
            if let Some(ContentBlock::Text { text, .. }) = output.content.get_mut(pos) {
                text.push_str(content);
            }
            if let Some(ev) = coalescer.offer(
                crate::api::DeltaKind::Text,
                pos,
                content.to_string(),
                &output,
            ) {
                let _ = sender.push(ev);
            }
        }

        // Reasoning fields (first non-empty wins).
        let reasoning_field = REASONING_FIELDS.iter().find(|f| {
            delta
                .get(**f)
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
        });
        if let Some(field) = reasoning_field {
            let text = delta[*field].as_str().unwrap_or("");
            // opencode-go labels its content-block reasoning as
            // `reasoning_content` on replay (upstream).
            let signature_field = if model.provider == "opencode-go" && *field == "reasoning" {
                "reasoning_content"
            } else {
                field
            };
            streamed_reasoning_field = Some(signature_field.to_string());
            let pos = match output.content.last() {
                Some(ContentBlock::Thinking { .. }) => output.content.len() - 1,
                _ => {
                    output.content.push(ContentBlock::Thinking {
                        thinking: String::new(),
                        thinking_signature: Some(signature_field.to_string()),
                        redacted: None,
                    });
                    let pos = output.content.len() - 1;
                    coalescer.push(
                        &sender,
                        &output,
                        AssistantMessageEvent::ThinkingStart {
                            content_index: pos,
                            partial: output.clone(),
                        },
                    );
                    pos
                }
            };
            if let Some(ContentBlock::Thinking { thinking, .. }) = output.content.get_mut(pos) {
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

        // Structured reasoning_details (OpenRouter et al.): replay metadata
        // only; merge consecutive text/summary deltas, keep encrypted
        // entries discrete.
        if let Some(details) = delta.get("reasoning_details").and_then(Value::as_array) {
            for raw_detail in details {
                let Some(detail) = parse_openai_reasoning_detail(raw_detail) else {
                    continue;
                };
                // ensureThinkingBlock("")
                if !matches!(output.content.last(), Some(ContentBlock::Thinking { .. })) {
                    output.content.push(ContentBlock::Thinking {
                        thinking: String::new(),
                        thinking_signature: None,
                        redacted: None,
                    });
                    let pos = output.content.len() - 1;
                    coalescer.push(
                        &sender,
                        &output,
                        AssistantMessageEvent::ThinkingStart {
                            content_index: pos,
                            partial: output.clone(),
                        },
                    );
                }
                append_openai_reasoning_detail(&mut streamed_reasoning_details, detail.clone());
            }
        }

        // GitHub Copilot's opaque reasoning state: replay metadata only, kept
        // until the block finalizes. It can arrive without any reasoning text.
        if let Some(opaque) = delta.get("reasoning_opaque").and_then(Value::as_str)
            && !opaque.is_empty()
        {
            if !matches!(output.content.last(), Some(ContentBlock::Thinking { .. })) {
                output.content.push(ContentBlock::Thinking {
                    thinking: String::new(),
                    thinking_signature: None,
                    redacted: None,
                });
                let pos = output.content.len() - 1;
                coalescer.push(
                    &sender,
                    &output,
                    AssistantMessageEvent::ThinkingStart {
                        content_index: pos,
                        partial: output.clone(),
                    },
                );
            }
            streamed_reasoning_opaque = Some(opaque.to_string());
        }

        // Tool calls.
        if let Some(tool_call_deltas) = delta.get("tool_calls").and_then(Value::as_array) {
            for tc in tool_call_deltas {
                let stream_index = tc.get("index").and_then(Value::as_u64);
                let id = tc.get("id").and_then(Value::as_str);
                // Grammar tools stream via `custom` (raw grammar text instead
                // of JSON arguments).
                let custom = tc.get("custom");
                let name = tc
                    .get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(Value::as_str)
                    .or_else(|| custom.and_then(|c| c.get("name")).and_then(Value::as_str));
                let args_delta = tc
                    .get("function")
                    .and_then(|f| f.get("arguments"))
                    .and_then(Value::as_str)
                    .or_else(|| custom.and_then(|c| c.get("input")).and_then(Value::as_str));

                // Find or create the block.
                let content_pos = if let Some(idx) = stream_index {
                    if let Some(state) = tool_calls_by_index.get(&idx) {
                        Some(state.content_pos)
                    } else if let Some(id) = id {
                        tool_calls_by_id.get(id).copied()
                    } else {
                        None
                    }
                } else {
                    id.and_then(|id| tool_calls_by_id.get(id).copied())
                };

                let content_pos = match content_pos {
                    Some(pos) => pos,
                    None => {
                        output.content.push(ContentBlock::ToolCall {
                            id: id.unwrap_or("").to_string(),
                            name: name.unwrap_or("").to_string(),
                            arguments: json!({}),
                            arguments_error: None,
                            thought_signature: None,
                            namespace: None,
                        });
                        let pos = output.content.len() - 1;
                        if let Some(idx) = stream_index {
                            tool_calls_by_index.insert(idx, ToolCallState::new(pos));
                        }
                        if let Some(id) = id {
                            tool_calls_by_id.insert(id.to_string(), pos);
                        }
                        coalescer.push(
                            &sender,
                            &output,
                            AssistantMessageEvent::ToolCallStart {
                                content_index: pos,
                                partial: output.clone(),
                            },
                        );
                        pos
                    }
                };

                // Late-arriving id/name.
                if let Some(ContentBlock::ToolCall {
                    id: bid,
                    name: bname,
                    ..
                }) = output.content.get_mut(content_pos)
                {
                    if bid.is_empty()
                        && let Some(id) = id
                    {
                        *bid = id.to_string();
                        tool_calls_by_id.insert(id.to_string(), content_pos);
                    }
                    if bname.is_empty()
                        && let Some(name) = name
                    {
                        *bname = name.to_string();
                    }
                }

                if let Some(args) = args_delta
                    && !args.is_empty()
                {
                    if let Some(idx) = stream_index {
                        let property = name.and_then(|n| grammar_properties.get(n)).cloned();
                        let state = tool_calls_by_index
                            .entry(idx)
                            .or_insert_with(|| ToolCallState::new(content_pos));
                        if state.grammar_property.is_none() {
                            state.grammar_property = property;
                        }
                        if let Some(property) = state.grammar_property.clone() {
                            state.partial_args.push_raw(args);
                            // Grammar tool: raw input becomes the single
                            // string property; deltas are re-packaged as
                            // input_json deltas.
                            let delta = state
                                .grammar_buffer
                                .append_delta(&property, state.partial_args.text(), false)
                                .ok()
                                .flatten()
                                .unwrap_or_default();
                            if !delta.is_empty() {
                                // Defer the full-arguments rebuild to the
                                // coalescer window (see F13 note below).
                                if coalescer.would_flush(
                                    crate::api::DeltaKind::ToolCall,
                                    content_pos,
                                    delta.len(),
                                ) && let Some(ContentBlock::ToolCall { arguments, .. }) =
                                    output.content.get_mut(content_pos)
                                {
                                    *arguments =
                                        json!({ property.clone(): state.partial_args.text() });
                                }
                                if let Some(ev) = coalescer.offer(
                                    crate::api::DeltaKind::ToolCall,
                                    content_pos,
                                    delta,
                                    &output,
                                ) {
                                    let _ = sender.push(ev);
                                }
                            }
                        } else {
                            state.partial_args.push_str(args);
                            // Feed every delta to the incremental parser,
                            // but snapshot only when a merged delta event is
                            // about to go out (and strict-finish at stream end).
                            if coalescer.would_flush(
                                crate::api::DeltaKind::ToolCall,
                                content_pos,
                                args.len(),
                            ) && let Some(parsed) = state.partial_args.preview()
                                && let Some(ContentBlock::ToolCall { arguments, .. }) =
                                    output.content.get_mut(content_pos)
                            {
                                *arguments = parsed;
                            }
                            if let Some(ev) = coalescer.offer(
                                crate::api::DeltaKind::ToolCall,
                                content_pos,
                                args.to_string(),
                                &output,
                            ) {
                                let _ = sender.push(ev);
                            }
                        }
                    } else {
                        let accumulated = unindexed_tool_args.entry(content_pos).or_default();
                        accumulated.push_str(args);
                        if coalescer.would_flush(
                            crate::api::DeltaKind::ToolCall,
                            content_pos,
                            args.len(),
                        ) && let Some(parsed) = accumulated.preview()
                            && let Some(ContentBlock::ToolCall { arguments, .. }) =
                                output.content.get_mut(content_pos)
                        {
                            *arguments = parsed;
                        }
                        if let Some(ev) = coalescer.offer(
                            crate::api::DeltaKind::ToolCall,
                            content_pos,
                            args.to_string(),
                            &output,
                        ) {
                            let _ = sender.push(ev);
                        }
                    }
                }
            }
        }
    }

    // --- termination ---
    // Serialize streamed replay data once, onto the thinking block(s)
    // (TS applyStreamedReplayData at thinking_end). Without either, the block
    // keeps the reasoning field name it was created with.
    let replay_signature = if !streamed_reasoning_details.is_empty() {
        serde_json::to_string(&streamed_reasoning_details).ok()
    } else {
        streamed_reasoning_opaque
            .as_deref()
            .map(|opaque| encode_opaque_signature(streamed_reasoning_field.as_deref(), opaque))
    };
    if let Some(signature) = replay_signature {
        for block in &mut output.content {
            if let ContentBlock::Thinking {
                thinking_signature, ..
            } = block
            {
                *thinking_signature = Some(signature.clone());
            }
        }
    }

    if let Some(error) = stream_error {
        let aborted = cancel.is_cancelled() || error.is_aborted();
        coalescer.flush_into(&sender, &output);
        fail!(output, sender, error.to_string(), aborted);
    }

    // Finalize all tool call blocks (parse final arguments + emit end events).
    // TS finishBlock parity: text/thinking blocks also get explicit
    // text_end/thinking_end events at stream end — openai-completions has no
    // per-block stop frames, so the adapter must synthesize them here rather
    // than letting them end implicitly.
    let content_len = output.content.len();
    for pos in 0..content_len {
        match output.content.get(pos) {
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
            _ => {}
        }
        if matches!(output.content.get(pos), Some(ContentBlock::ToolCall { .. })) {
            let state = tool_calls_by_index
                .values_mut()
                .find(|s| s.content_pos == pos);
            let final_args = if let Some(state) = state {
                state.finish_arguments()
            } else if let Some(arguments) = unindexed_tool_args.get_mut(&pos) {
                arguments.finish()
            } else {
                ToolCallArgumentsStream::new().finish()
            };
            if let Some(ContentBlock::ToolCall {
                arguments,
                arguments_error,
                ..
            }) = output.content.get_mut(pos)
            {
                *arguments = final_args.0;
                *arguments_error = final_args.1;
            }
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
    }

    if !has_finish_reason && !compat.supports_finish_reason {
        output.stop_reason = if output.has_tool_calls() {
            StopReason::ToolUse
        } else {
            StopReason::Stop
        };
    }
    if let Some(native) = native_finish_reason.as_deref() {
        flag_openrouter_empty_stop(&mut output, native);
    }
    if output.stop_reason == StopReason::Error {
        let message = output
            .error_message
            .clone()
            .unwrap_or_else(|| "Provider returned an error stop reason".into());
        coalescer.flush_into(&sender, &output);
        fail!(output, sender, message, false);
    }
    if (compat.supports_finish_reason && !has_finish_reason)
        || output.stop_reason == StopReason::Pending
    {
        coalescer.flush_into(&sender, &output);
        fail!(
            output,
            sender,
            "Stream ended without finish_reason".to_string(),
            false,
        );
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
    #![allow(unsafe_code)] // Azure environment fixtures
    use super::super::generic_model;
    use super::*;

    static AZURE_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    struct RestoreEnv(&'static str, Option<String>);

    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            unsafe {
                if let Some(value) = &self.1 {
                    std::env::set_var(self.0, value);
                } else {
                    std::env::remove_var(self.0);
                }
            }
        }
    }

    fn set_env(name: &'static str, value: Option<&str>) -> RestoreEnv {
        let previous = std::env::var(name).ok();
        unsafe {
            if let Some(value) = value {
                std::env::set_var(name, value);
            } else {
                std::env::remove_var(name);
            }
        }
        RestoreEnv(name, previous)
    }

    /// Kimi reports top-level `usage.cached_tokens` (TS #8075): it must
    /// count as cache reads, not normal input tokens.
    #[test]
    fn top_level_cached_tokens_count_as_cache_reads() {
        let model = generic_model("kimi-coding", "https://api.kimi.com/coding/v1");
        let usage = parse_chunk_usage(
            &json!({
                "prompt_tokens": 100,
                "completion_tokens": 10,
                "cached_tokens": 40,
            }),
            &model,
        );
        assert_eq!(usage.cache_read, 40);
        assert_eq!(usage.input, 60);
        assert_eq!(usage.total_tokens, 110);
    }

    /// Copilot's usage chunk puts reasoning_tokens directly on usage rather
    /// than under completion_tokens_details.
    #[test]
    fn top_level_reasoning_tokens_are_reported() {
        let model = generic_model("github-copilot", "https://api.individual.githubcopilot.com");
        let usage = parse_chunk_usage(
            &json!({
                "prompt_tokens": 10,
                "completion_tokens": 40,
                "prompt_tokens_details": { "cached_tokens": 0 },
                "reasoning_tokens": 30,
            }),
            &model,
        );
        assert_eq!(usage.reasoning, Some(30));
        assert_eq!(usage.output, 40);
        assert_eq!(usage.total_tokens, 50);

        let nested_zero = parse_chunk_usage(
            &json!({
                "completion_tokens": 40,
                "completion_tokens_details": { "reasoning_tokens": 0 },
                "reasoning_tokens": 30,
            }),
            &model,
        );
        assert_eq!(nested_zero.reasoning, Some(30));
    }

    #[test]
    fn azure_completions_resolve_endpoint_and_deployment_without_changing_model_id() {
        let _guard = AZURE_ENV_LOCK.blocking_lock();
        let _base = set_env(
            "AZURE_OPENAI_BASE_URL",
            Some("https://example.openai.azure.com/openai?ignored=1"),
        );
        let _resource = set_env("AZURE_OPENAI_RESOURCE_NAME", None);
        let _map = set_env(
            "AZURE_OPENAI_DEPLOYMENT_NAME_MAP",
            Some("other=other-deployment,test-model=foundry-deployment"),
        );
        let model = generic_model("azure", "");
        let context = Context {
            messages: vec![crate::types::Message::user("Hello")],
            ..Default::default()
        };
        let options = StreamOptions::default();
        let compat = get_compat(&model);
        let params = request_params(
            &model,
            &context,
            &options,
            &compat,
            crate::provider::CacheRetention::Short,
        );

        assert_eq!(
            request_base_url(&model).unwrap(),
            "https://example.openai.azure.com/openai/v1"
        );
        assert_eq!(params["model"], "foundry-deployment");
        assert_eq!(model.id, "test-model");
        assert_eq!(model.provider, "azure");
    }

    #[tokio::test]
    async fn azure_completions_missing_endpoint_is_an_in_band_stream_error() {
        let _guard = AZURE_ENV_LOCK.lock().await;
        let _base = set_env("AZURE_OPENAI_BASE_URL", None);
        let _resource = set_env("AZURE_OPENAI_RESOURCE_NAME", None);
        let model = generic_model("azure", "");
        let context = Context {
            messages: vec![crate::types::Message::user("Hello")],
            ..Default::default()
        };
        let options = StreamOptions {
            api_key: Some("test-key".to_string()),
            ..Default::default()
        };

        let result = crate::provider::Provider::stream(
            &super::super::OpenAiCompletionsProvider,
            &model,
            &context,
            options,
        )
        .result()
        .await;

        assert_eq!(result.stop_reason, StopReason::Error);
        assert!(
            result
                .error_message
                .as_deref()
                .is_some_and(|message| message.contains("Azure OpenAI base URL is required")),
            "{:?}",
            result.error_message
        );
        assert_eq!(result.model, "test-model");
        assert_eq!(result.provider, "azure");
    }

    /// Grammar/custom input is plain text. Finalization must preserve it
    /// verbatim instead of routing it through JSON preview or strict finish.
    #[test]
    fn grammar_tool_finish_preserves_raw_non_json_input() {
        let raw = "SELECT * FROM logs WHERE message = '{unterminated";
        let mut state = ToolCallState::new(0);
        state.grammar_property = Some("input".to_string());
        state.partial_args.push_raw(raw);

        let (arguments, error) = state.finish_arguments();

        assert_eq!(arguments, json!({ "input": raw }));
        assert_eq!(error, None);
        assert_eq!(state.partial_args.text(), raw);
    }
}
