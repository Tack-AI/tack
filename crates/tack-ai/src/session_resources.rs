//! Session-scoped provider resources.
//!
//! Call this when a session ends (`Some(session_id)`), or during shutdown/test
//! isolation (`None`). Providers also bound and expire their own entries so
//! callers which cannot provide lifecycle notifications cannot leak them
//! indefinitely.

/// Release provider state associated with a session, or all such state when
/// `session_id` is `None`.
pub fn cleanup_session_resources(session_id: Option<&str>) {
    crate::api::strict_tool_rejections::cleanup(session_id);
}
