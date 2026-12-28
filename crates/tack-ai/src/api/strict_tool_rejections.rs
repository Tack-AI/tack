//! Shared recognition and session memory for Claude strict-tool rejections.
//!
//! Anthropic and Bedrock can use the same rejection recognizer. Bedrock only
//! needs it when it actually emits strict tools; this module does not add a
//! strict request path to providers that do not have one.

use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const MAX_REJECTED_SESSIONS: usize = 10_000;
// Library users may not notify us when a session ends. Expiration supplements
// explicit cleanup so abandoned sessions cannot live in this global map forever.
const REJECTED_SESSION_TTL: Duration = Duration::from_secs(24 * 60 * 60);

const STRICT_TOOL_LIMIT_ERROR_MESSAGES: &[&str] = &[
    "The compiled grammar is too large",
    "Too many strict tools (",
    "Schemas contains too many parameters with union types (",
];
const STRICT_TOOL_SCHEMA_ERROR_MESSAGE: &str =
    "is not supported, because it is not a JSON Schema keyword";

/// Why a provider refused a request's strict tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StrictToolRejectionReason {
    LimitsExceeded,
    SchemaUnsupported,
}

impl StrictToolRejectionReason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::LimitsExceeded => "strict_tool_limits_exceeded",
            Self::SchemaUnsupported => "strict_tool_schema_unsupported",
        }
    }
}

/// Recognize only Anthropic's known strict-tool failures, never arbitrary
/// schema validation errors. Shared with the Bedrock sibling when needed.
pub(crate) fn strict_tool_rejection_reason(message: &str) -> Option<StrictToolRejectionReason> {
    if STRICT_TOOL_LIMIT_ERROR_MESSAGES
        .iter()
        .any(|needle| message.contains(needle))
    {
        return Some(StrictToolRejectionReason::LimitsExceeded);
    }
    if message.contains(STRICT_TOOL_SCHEMA_ERROR_MESSAGE) {
        return Some(StrictToolRejectionReason::SchemaUnsupported);
    }
    None
}

#[derive(Debug)]
struct Entry {
    session_id: String,
    marked_at: Instant,
}

/// Insertion-ordered, expiring set. Re-marking moves an entry to the back, so
/// both capacity eviction and expiration have deterministic oldest-first
/// behavior. A VecDeque also keeps the auxiliary ordering storage bounded;
/// stale index entries cannot accumulate independently of the set.
#[derive(Debug)]
struct RejectedSessions {
    entries: VecDeque<Entry>,
    capacity: usize,
    ttl: Duration,
}

impl RejectedSessions {
    fn new(capacity: usize, ttl: Duration) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity,
            ttl,
        }
    }

    fn purge_expired(&mut self, now: Instant) {
        let ttl = self.ttl;
        self.entries
            .retain(|entry| now.saturating_duration_since(entry.marked_at) < ttl);
    }

    fn mark_at(&mut self, session_id: &str, now: Instant) {
        self.purge_expired(now);
        self.entries.retain(|entry| entry.session_id != session_id);
        self.entries.push_back(Entry {
            session_id: session_id.to_string(),
            marked_at: now,
        });
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }

    fn contains_at(&mut self, session_id: &str, now: Instant) -> bool {
        self.purge_expired(now);
        self.entries
            .iter()
            .any(|entry| entry.session_id == session_id)
    }

    fn cleanup(&mut self, session_id: Option<&str>) {
        if let Some(session_id) = session_id {
            self.entries.retain(|entry| entry.session_id != session_id);
        } else {
            self.entries.clear();
        }
    }
}

static REJECTED_SESSIONS: LazyLock<Mutex<RejectedSessions>> = LazyLock::new(|| {
    Mutex::new(RejectedSessions::new(
        MAX_REJECTED_SESSIONS,
        REJECTED_SESSION_TTL,
    ))
});

fn with_sessions<T>(f: impl FnOnce(&mut RejectedSessions) -> T) -> T {
    let mut sessions = REJECTED_SESSIONS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut sessions)
}

pub(crate) fn mark_strict_tools_rejected(session_id: Option<&str>) {
    let Some(session_id) = session_id else {
        return;
    };
    with_sessions(|sessions| sessions.mark_at(session_id, Instant::now()));
}

pub(crate) fn have_strict_tools_been_rejected(session_id: Option<&str>) -> bool {
    let Some(session_id) = session_id else {
        return false;
    };
    with_sessions(|sessions| sessions.contains_at(session_id, Instant::now()))
}

pub(crate) fn cleanup(session_id: Option<&str>) {
    with_sessions(|sessions| sessions.cleanup(session_id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_only_known_strict_tool_rejections() {
        for message in [
            "The compiled grammar is too large, which would cause performance issues.",
            "Too many strict tools (32). The maximum number of strict tools supported is 20.",
            "Schemas contains too many parameters with union types (480 parameters with type arrays or anyOf).",
        ] {
            assert_eq!(
                strict_tool_rejection_reason(message),
                Some(StrictToolRejectionReason::LimitsExceeded)
            );
        }
        assert_eq!(
            strict_tool_rejection_reason(
                "tools.create.input_schema: property 'x-order' is not supported, because it is not a JSON Schema keyword. Remove it."
            ),
            Some(StrictToolRejectionReason::SchemaUnsupported)
        );
        for message in [
            "Invalid tool schema",
            "The compiled grammar is too small",
            "x-order is unsupported in this unrelated validation error",
        ] {
            assert_eq!(strict_tool_rejection_reason(message), None);
        }
    }

    #[test]
    fn session_set_evicts_expires_and_cleans_up() {
        let mut sessions = RejectedSessions::new(2, Duration::from_secs(60));
        let now = Instant::now();
        sessions.mark_at("a", now);
        sessions.mark_at("b", now + Duration::from_secs(1));
        assert!(sessions.contains_at("a", now + Duration::from_secs(2)));
        assert!(!sessions.contains_at("missing", now + Duration::from_secs(2)));

        // Re-marking makes an entry newest and does not duplicate its storage.
        sessions.mark_at("a", now + Duration::from_secs(3));
        sessions.mark_at("c", now + Duration::from_secs(4));
        assert_eq!(sessions.entries.len(), 2);
        assert!(!sessions.contains_at("b", now + Duration::from_secs(4)));
        assert!(sessions.contains_at("a", now + Duration::from_secs(4)));
        assert!(sessions.contains_at("c", now + Duration::from_secs(4)));

        assert!(!sessions.contains_at("a", now + Duration::from_secs(64)));
        sessions.cleanup(Some("c"));
        assert!(!sessions.contains_at("c", now + Duration::from_secs(65)));
        sessions.mark_at("d", now);
        sessions.cleanup(None);
        assert!(sessions.entries.is_empty());
    }
}
