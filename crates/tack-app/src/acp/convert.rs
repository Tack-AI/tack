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

fn blocks_text(blocks: &[tack_ai::InputContentBlock]) -> String {
    blocks
        .iter()
        .map(|b| match b {
            tack_ai::InputContentBlock::Text { text, .. } => text.as_str(),
            tack_ai::InputContentBlock::Image { .. } => "[image]",
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn result_text(result: &tack_agent_core::AgentToolResult) -> String {
    blocks_text(&result.content)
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

/// Per-result byte budget for `session/load` replay.
///
/// Replay re-sends the visible transcript in one burst, and a long session
/// holds hundreds of tool results (bash alone keeps up to 2000 lines each).
/// Clients show only the first screenful of a card until the user expands
/// it, so shipping every byte is waste — but sending none at all is worse:
/// clients that resume a session from the agent (Zed, JetBrains) show every
/// tool call as an empty card and cannot even expand it, making a finished
/// session look like every command failed silently.
const REPLAY_TOOL_OUTPUT_BUDGET: usize = 8 * 1024;

fn floor_boundary(text: &str, mut idx: usize) -> usize {
    while !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_boundary(text: &str, mut idx: usize) -> usize {
    while idx < text.len() && !text.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

/// Clip `text` to [`REPLAY_TOOL_OUTPUT_BUDGET`], keeping a head and a tail
/// window: the head holds prompt echoes and early matches, the tail holds
/// errors and the tool's own truncation/exit-status suffix.
fn clip_for_replay(text: &str) -> String {
    if text.len() <= REPLAY_TOOL_OUTPUT_BUDGET {
        return text.to_string();
    }
    let half = REPLAY_TOOL_OUTPUT_BUDGET / 2;
    let head_end = floor_boundary(text, half);
    let tail_start = ceil_boundary(text, text.len() - half).max(head_end);
    format!(
        "{}\n\n… [session replay: {} bytes omitted]\n\n{}",
        &text[..head_end],
        tail_start - head_end,
        &text[tail_start..],
    )
}

/// Build replay updates for `session/load` from persisted messages: user and
/// assistant text/thinking as single chunks; tool calls as cards and their
/// results as completed/failed updates carrying the (budgeted) output.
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
                // Complete the card and attach what the tool printed: without
                // it, a resumed session shows every tool call as an empty,
                // non-expandable card (Zed/JetBrains render nothing for a
                // result whose content is absent).
                let text = clip_for_replay(&blocks_text(&t.content));
                let mut fields = ToolCallUpdateFields::new().status(if t.is_error {
                    ToolCallStatus::Failed
                } else {
                    ToolCallStatus::Completed
                });
                if !text.is_empty() {
                    fields = fields.content(vec![ToolCallContent::from(ContentBlock::Text(
                        TextContent::new(fenced_output(&text)),
                    ))]);
                }
                updates.push(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                    t.tool_call_id.clone(),
                    fields,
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

    fn tool_result(id: &str, text: &str, is_error: bool) -> tack_agent_core::AgentMessage {
        tack_agent_core::AgentMessage::ToolResult(tack_ai::ToolResultMessage {
            tool_call_id: id.into(),
            tool_name: "bash".into(),
            content: vec![tack_ai::InputContentBlock::text(text)],
            details: None,
            usage: None,
            is_error,
            timestamp: 0,
        })
    }

    /// Resumed sessions (Zed/JetBrains call `session/load`) must show what a
    /// command printed; an update with no content renders as an empty card
    /// that the user cannot even expand.
    #[test]
    fn replay_includes_tool_output() {
        let updates = replay_updates_for_messages(&[tool_result("t1", "hi\n---\nbye", false)]);
        let SessionUpdate::ToolCallUpdate(update) = &updates[0] else {
            panic!("expected a tool call update");
        };
        assert_eq!(update.fields.status, Some(ToolCallStatus::Completed));
        let Some(ToolCallContent::Content(content)) =
            update.fields.content.as_ref().and_then(|c| c.first())
        else {
            panic!("expected text content");
        };
        let ContentBlock::Text(text) = &content.content else {
            panic!("expected a text block");
        };
        // Fenced so Markdown-rendering clients keep the payload verbatim.
        assert_eq!(text.text, "```\nhi\n---\nbye\n```");
    }

    #[test]
    fn replay_marks_failed_results() {
        let updates = replay_updates_for_messages(&[tool_result("t1", "boom", true)]);
        let SessionUpdate::ToolCallUpdate(update) = &updates[0] else {
            panic!("expected a tool call update");
        };
        assert_eq!(update.fields.status, Some(ToolCallStatus::Failed));
        assert!(update.fields.content.is_some());
    }

    #[test]
    fn replay_budgets_huge_output_head_and_tail() {
        let body = format!("FIRST {}", "x".repeat(REPLAY_TOOL_OUTPUT_BUDGET * 2));
        let body = format!("{body} LAST");
        let updates = replay_updates_for_messages(&[tool_result("t1", &body, false)]);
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
        assert!(text.text.contains("FIRST"));
        assert!(text.text.contains("LAST"));
        assert!(text.text.contains("bytes omitted"));
        assert!(
            text.text.len() < body.len(),
            "replay must not ship the whole result"
        );
    }

    #[test]
    fn replay_clip_respects_char_boundaries() {
        // Multi-byte chars straddling the budget must not be split (a split
        // would panic on slicing, not just mojibake).
        let text = "漢".repeat(REPLAY_TOOL_OUTPUT_BUDGET);
        let clipped = clip_for_replay(&text);
        assert!(clipped.contains("bytes omitted"));
        assert!(clipped.chars().count() < text.chars().count());
    }
}
