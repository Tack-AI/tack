//! Event conversion: pi `AgentEvent` → ACP `session/update` notifications.

use agent_client_protocol::{
    ContentBlock, ContentChunk, SessionUpdate, TextContent, ToolCall, ToolCallContent,
    ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields, ToolKind,
};
use serde_json::Value;
use tack_agent_core::AgentEvent;

pub fn tool_kind(tool_name: &str) -> ToolKind {
    match tool_name {
        "read" => ToolKind::Read,
        "edit" | "write" => ToolKind::Edit,
        "grep" | "find" | "ls" => ToolKind::Search,
        "bash" => ToolKind::Execute,
        _ => ToolKind::Other,
    }
}

fn tool_title(tool_name: &str, args: &Value) -> String {
    let key_arg = match tool_name {
        "bash" => args.get("command").and_then(Value::as_str).unwrap_or(""),
        "grep" => args.get("pattern").and_then(Value::as_str).unwrap_or(""),
        "find" => args.get("pattern").and_then(Value::as_str).unwrap_or(""),
        _ => args.get("path").and_then(Value::as_str).unwrap_or(""),
    };
    let one_line = key_arg.replace('\n', " ");
    let truncated = if one_line.chars().count() > 80 {
        format!("{}…", one_line.chars().take(80).collect::<String>())
    } else {
        one_line
    };
    if truncated.is_empty() {
        tool_name.to_string()
    } else {
        format!("{tool_name} {truncated}")
    }
}

fn text_chunk(text: impl Into<String>) -> ContentChunk {
    ContentChunk::new(ContentBlock::Text(TextContent::new(text.into())))
}

fn result_text(result: &tack_agent_core::AgentToolResult) -> String {
    result
        .content
        .iter()
        .map(|b| match b {
            tack_ai::InputContentBlock::Text { text, .. } => text.as_str(),
            tack_ai::InputContentBlock::Image { .. } => "[image]",
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Wrap tool output in a fenced code block before it reaches the client.
///
/// ACP leaves text rendering to the client, and some render it as Markdown
/// (JetBrains AI Chat does). Raw command/file output is full of
/// Markdown-active syntax: a `---` separator promotes the lines above it to a
/// setext heading (bold, ~1.5x body size — the "huge font" bug), `docs/*.md`
/// opens runaway emphasis, leading `-`/`+` become list items, indented lines
/// become nested code blocks. Fencing keeps the payload verbatim in Markdown
/// clients and is plain text for clients that don't parse Markdown.
///
/// The fence is one backtick longer than any run inside `text`, so outputs that
/// contain their own code fences still round-trip.
fn fenced_output(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut longest_run = 0;
    let mut current_run = 0;
    for ch in text.chars() {
        if ch == '`' {
            current_run += 1;
            longest_run = longest_run.max(current_run);
        } else {
            current_run = 0;
        }
    }
    let fence = "`".repeat(longest_run.max(2) + 1);
    let newline = if text.ends_with('\n') { "" } else { "\n" };
    format!("{fence}\n{text}{newline}{fence}")
}

/// Convert an agent event into zero or more session updates.
pub fn event_to_updates(event: &AgentEvent) -> Vec<SessionUpdate> {
    match event {
        AgentEvent::MessageUpdate {
            assistant_message_event,
            ..
        } => {
            use tack_ai::AssistantMessageEvent as E;
            match assistant_message_event {
                E::TextDelta { delta, .. } => {
                    vec![SessionUpdate::AgentMessageChunk(text_chunk(delta.clone()))]
                }
                E::ThinkingDelta { delta, .. } => {
                    vec![SessionUpdate::AgentThoughtChunk(text_chunk(delta.clone()))]
                }
                _ => Vec::new(),
            }
        }
        AgentEvent::ToolExecutionStart {
            tool_call_id,
            tool_name,
            args,
        } => {
            vec![SessionUpdate::ToolCall(
                ToolCall::new(tool_call_id.clone(), tool_title(tool_name, args))
                    .kind(tool_kind(tool_name))
                    .status(ToolCallStatus::InProgress)
                    .raw_input(args.clone()),
            )]
        }
        AgentEvent::ToolExecutionUpdate {
            tool_call_id,
            partial_result,
            ..
        } => {
            let text = result_text(partial_result);
            if text.is_empty() {
                return Vec::new();
            }
            vec![SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                tool_call_id.clone(),
                ToolCallUpdateFields::new()
                    .status(ToolCallStatus::InProgress)
                    .content(vec![ToolCallContent::from(ContentBlock::Text(
                        TextContent::new(fenced_output(&text)),
                    ))]),
            ))]
        }
        AgentEvent::ToolExecutionEnd {
            tool_call_id,
            result,
            is_error,
            ..
        } => {
            vec![SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                tool_call_id.clone(),
                ToolCallUpdateFields::new()
                    .status(if *is_error {
                        ToolCallStatus::Failed
                    } else {
                        ToolCallStatus::Completed
                    })
                    .content(vec![ToolCallContent::from(ContentBlock::Text(
                        TextContent::new(fenced_output(&result_text(result))),
                    ))])
                    .raw_output(result.details.clone()),
            ))]
        }
        _ => Vec::new(),
    }
}

/// Map the loop's terminal stop reason to ACP's.
pub fn stop_reason_for(
    reason: tack_ai::StopReason,
    cancelled: bool,
) -> agent_client_protocol::StopReason {
    use agent_client_protocol::StopReason as Acp;
    if cancelled {
        return Acp::Cancelled;
    }
    match reason {
        tack_ai::StopReason::Length => Acp::MaxTokens,
        _ => Acp::EndTurn,
    }
}

/// Build replay updates for `session/load` from persisted messages: user and
/// assistant text/thinking as single chunks; tool calls as completed cards
/// (outputs skipped to keep replay cheap).
pub fn replay_updates_for_messages(
    messages: &[tack_agent_core::AgentMessage],
) -> Vec<SessionUpdate> {
    use tack_agent_core::AgentMessage;
    let mut updates = Vec::new();
    for message in messages {
        match message {
            AgentMessage::User(u) => {
                let text = match &u.content {
                    tack_ai::UserContent::Text(t) => t.clone(),
                    tack_ai::UserContent::Blocks(blocks) => blocks
                        .iter()
                        .filter_map(|b| match b {
                            tack_ai::InputContentBlock::Text { text, .. } => Some(text.as_str()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                };
                if !text.is_empty() {
                    updates.push(SessionUpdate::UserMessageChunk(text_chunk(text)));
                }
            }
            AgentMessage::Assistant(a) => {
                for block in &a.content {
                    match block {
                        tack_ai::ContentBlock::Text { text, .. } if !text.is_empty() => {
                            updates
                                .push(SessionUpdate::AgentMessageChunk(text_chunk(text.clone())));
                        }
                        tack_ai::ContentBlock::Thinking { thinking, .. }
                            if !thinking.is_empty() =>
                        {
                            updates.push(SessionUpdate::AgentThoughtChunk(text_chunk(
                                thinking.clone(),
                            )));
                        }
                        tack_ai::ContentBlock::ToolCall {
                            id,
                            name,
                            arguments,
                            ..
                        } => {
                            updates.push(SessionUpdate::ToolCall(
                                ToolCall::new(id.clone(), tool_title(name, arguments))
                                    .kind(tool_kind(name))
                                    .status(ToolCallStatus::Completed)
                                    .raw_input(arguments.clone()),
                            ));
                        }
                        _ => {}
                    }
                }
            }
            AgentMessage::ToolResult(t) => {
                // Mark the call completed; skip output (replay perf).
                updates.push(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                    t.tool_call_id.clone(),
                    ToolCallUpdateFields::new().status(if t.is_error {
                        ToolCallStatus::Failed
                    } else {
                        ToolCallStatus::Completed
                    }),
                )));
            }
            _ => {}
        }
    }
    updates
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn fences_plain_output() {
        let out = fenced_output("== check 1\n---\nchecks complete");
        assert_eq!(out, "```\n== check 1\n---\nchecks complete\n```");
    }

    #[test]
    fn fence_outgrows_backtick_runs() {
        // Output that already contains a fenced block must not close ours early.
        let out = fenced_output("before\n```\ninner\n```\nafter");
        assert!(out.starts_with("````\n"));
        assert!(out.ends_with("\n````"));
    }

    #[test]
    fn empty_output_stays_empty() {
        assert_eq!(fenced_output(""), "");
    }

    #[test]
    fn tool_result_end_update_is_fenced() {
        let result = tack_agent_core::AgentToolResult {
            content: vec![tack_ai::InputContentBlock::text("ok\n---\nstill ok")],
            details: serde_json::Value::Null,
            usage: None,
            terminate: false,
            added_tool_names: None,
        };
        let event = AgentEvent::ToolExecutionEnd {
            tool_call_id: "t1".into(),
            tool_name: "bash".into(),
            result,
            is_error: false,
        };
        let updates = event_to_updates(&event);
        let SessionUpdate::ToolCallUpdate(update) = &updates[0] else {
            panic!("expected a tool call update");
        };
        let Some(ToolCallContent::Content(content)) =
            update.fields.content.as_ref().and_then(|c| c.first())
        else {
            panic!("expected text content");
        };
        let ContentBlock::Text(text) = &content.content else {
            panic!("expected a text block");
        };
        assert!(text.text.starts_with("```\n"));
    }
}
