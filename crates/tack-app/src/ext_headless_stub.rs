//! No-op `ext_headless` replacement for builds without the `ext` feature
//! (aliased as `crate::ext_headless` from lib.rs).

use std::sync::Arc;

use serde_json::Value;

/// Session mutation endpoint mirrored from the ext-enabled implementation.
/// It is used by print/RPC even without plugins, so the trait and its native
/// usage record must exist in feature-off builds too.
#[async_trait::async_trait]
#[allow(dead_code)]
pub(crate) trait HeadlessSessionEntryAppender: Send + Sync {
    async fn append_entry(&self, custom_type: String, data: Option<Value>) -> Result<(), String>;

    async fn append_usage(&self, record: SessionUsageRecord) -> Result<(), String>;
}

#[derive(Clone, Debug)]
pub(crate) struct SessionUsageRecord {
    pub(crate) kind: String,
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) usage: tack_ai::Usage,
    pub(crate) note: Option<String>,
    pub(crate) attribution: Option<tack_session::UsageAttribution>,
}

/// Late-bound owner placeholder: feature-off print/RPC installs an appender,
/// but there is no plugin that could consume it.
#[derive(Clone, Default)]
pub(crate) struct HeadlessSessionControl;

impl HeadlessSessionControl {
    pub(crate) fn set_appender(&self, _appender: Arc<dyn HeadlessSessionEntryAppender>) {}
}

/// Headless host services (real impl degrades plugin UI/exec requests for
/// print/rpc/acp modes). Without extensions no plugin exists to serve.
#[derive(Debug)]
pub struct HeadlessExtServices {
    _private: (),
}

impl HeadlessExtServices {
    pub(crate) fn session_control(&self) -> HeadlessSessionControl {
        HeadlessSessionControl
    }

    pub fn new(
        _mode: &'static str,
        _trusted: bool,
        _bridge_state: Arc<crate::ext_provider_bridge::ProviderBridgeState>,
    ) -> Arc<Self> {
        Arc::new(HeadlessExtServices { _private: () })
    }

    /// Remote-mode constructor (real impl routes plugin UI to clients).
    /// Without extensions no plugin exists to serve, so the bridge is
    /// accepted and dropped.
    pub fn new_with_remote(
        _mode: &'static str,
        _trusted: bool,
        _bridge_state: Arc<crate::ext_provider_bridge::ProviderBridgeState>,
        _remote: Arc<crate::remote::ext_bridge::RemoteExtBridge>,
    ) -> Arc<Self> {
        Arc::new(HeadlessExtServices { _private: () })
    }
}
