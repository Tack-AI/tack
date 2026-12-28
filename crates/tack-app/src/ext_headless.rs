//! Headless host services for non-TUI run modes (print / rpc / acp /
//! remote), implementing the v3 [`PeerHandler`] surface.
//!
//! Plugins keep working in headless modes — tools, interception,
//! lifecycle events, `exec/run` (trust-gated) — but anything that needs a
//! terminal UI is degraded deterministically:
//!
//! - `ui/notify`: accepted, forwarded to the tracing log;
//! - `ui/select` / `ui/confirm` / `ui/input`: `ERR_CAPABILITY_NOT_GRANTED`
//!   — there is no user to ask (the initialize payload's `mode` and
//!   `capabilities` tell the plugin). EXCEPTION: in "remote" mode (built
//!   via [`HeadlessExtServices::new_with_remote`]) these cross to
//!   dialog-capable clients over the protocol (`ext_dialog_request`,
//!   first answer wins; none connected → capability-not-granted), and
//!   `widgets/update` applies + broadcasts (`ext_widget_update`) instead
//!   of being ignored;
//! - `host/registerProvider`: honored — provider registration is
//!   mode-independent (it writes the process-global runtime registry that
//!   every mode's model resolution reads); `bridge: true` additionally
//!   wires the plugin connection as the serving endpoint;
//! - `session/appendEntry` and `session/appendUsage`: available after the
//!   active mode installs its live session owner; other `session/*` and
//!   `snapshot/get` remain unavailable without a session owner;
//! - `exec/run`: honored when the context is trusted, run inline with the
//!   same shell + timeout semantics as the TUI path (`run_ext_exec` is
//!   shared).

use std::sync::Arc;

use serde_json::Value;
use tack_ext::rpc3::{
    ERR_CAPABILITY_NOT_GRANTED, ERR_METHOD_NOT_FOUND, ERR_POLICY_DENIED, ErrorObject,
};
use tack_ext::v3::PeerHandler;

fn service_error(code: i64, message: impl Into<String>) -> ErrorObject {
    ErrorObject {
        code,
        message: message.into(),
        data: None,
    }
}

/// Session mutation endpoint installed by modes that own a live session.
/// Keeping the owner behind a trait avoids making the plugin services depend
/// on a particular mode's state layout (print and RPC synchronize sessions
/// differently).
#[async_trait::async_trait]
pub(crate) trait HeadlessSessionEntryAppender: Send + Sync {
    async fn append_entry(&self, custom_type: String, data: Option<Value>) -> Result<(), String>;

    async fn append_usage(&self, record: SessionUsageRecord) -> Result<(), String>;
}

/// A validated `session/appendUsage` request in the session crate's native
/// types. Protocol integers are unsigned and every required Usage/Cost field
/// is checked by generated-type deserialization before this conversion.
#[derive(Clone, Debug)]
pub(crate) struct SessionUsageRecord {
    pub(crate) kind: String,
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) usage: tack_ai::Usage,
    pub(crate) note: Option<String>,
    pub(crate) attribution: Option<tack_session::UsageAttribution>,
}

pub(crate) fn validate_session_usage(params: Value) -> Result<SessionUsageRecord, String> {
    let params: tack_ext::rpc3::AppendUsageParams =
        serde_json::from_value(params).map_err(|e| format!("bad usage params: {e}"))?;
    for (name, value) in [
        ("kind", &params.kind),
        ("provider", &params.provider),
        ("model", &params.model),
    ] {
        if value.trim().is_empty() {
            return Err(format!("session/appendUsage needs a non-empty {{{name}}}"));
        }
    }
    let usage = params.usage;
    Ok(SessionUsageRecord {
        kind: params.kind,
        provider: params.provider,
        model: params.model,
        usage: tack_ai::Usage {
            input: usage.input,
            output: usage.output,
            cache_read: usage.cache_read,
            cache_write: usage.cache_write,
            cache_write_1h: usage.cache_write1h,
            reasoning: usage.reasoning,
            total_tokens: usage.total_tokens,
            cost: tack_ai::UsageCost {
                input: usage.cost.input,
                output: usage.cost.output,
                cache_read: usage.cost.cache_read,
                cache_write: usage.cost.cache_write,
                total: usage.cost.total,
            },
        },
        note: params.note,
        attribution: None,
    })
}

/// Plain session owner used by modes whose wire protocol has no generic
/// `entry_appended` event (currently ACP). The session lock covers only the
/// synchronous persistence append.
pub(crate) struct SharedSessionEntryAppender {
    session: Arc<tokio::sync::Mutex<tack_session::SessionManager>>,
}

impl SharedSessionEntryAppender {
    pub(crate) fn new(session: Arc<tokio::sync::Mutex<tack_session::SessionManager>>) -> Self {
        Self { session }
    }
}

#[async_trait::async_trait]
impl HeadlessSessionEntryAppender for SharedSessionEntryAppender {
    async fn append_entry(&self, custom_type: String, data: Option<Value>) -> Result<(), String> {
        self.session
            .lock()
            .await
            .append_custom_entry(&custom_type, data)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    async fn append_usage(&self, record: SessionUsageRecord) -> Result<(), String> {
        self.session
            .lock()
            .await
            .append_usage(
                &record.kind,
                &record.provider,
                &record.model,
                record.usage,
                record.note,
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Late-bound session owner. Extensions are loaded before RPC constructs its
/// shared state, so the endpoint is installed after that state exists but
/// before the first `sessionStart` notification.
#[derive(Clone, Default)]
pub(crate) struct HeadlessSessionControl {
    appender: Arc<std::sync::RwLock<Option<Arc<dyn HeadlessSessionEntryAppender>>>>,
}

impl HeadlessSessionControl {
    pub(crate) fn set_appender(&self, appender: Arc<dyn HeadlessSessionEntryAppender>) {
        *self
            .appender
            .write()
            .expect("headless session appender lock poisoned") = Some(appender);
    }

    fn appender(&self) -> Option<Arc<dyn HeadlessSessionEntryAppender>> {
        self.appender
            .read()
            .expect("headless session appender lock poisoned")
            .clone()
    }
}

/// Plugin `exec/run` request via the platform shell with a timeout.
/// Shared by the TUI bridge and the headless services.
pub(crate) async fn run_ext_exec(
    params: &tack_ext::rpc3::ExecRunParams,
) -> tack_ext::rpc3::ExecRunResult {
    use tokio::io::AsyncReadExt as _;
    let (program, args) = if cfg!(windows) {
        ("cmd", vec!["/c".to_string(), params.command.clone()])
    } else {
        ("sh", vec!["-c".to_string(), params.command.clone()])
    };
    let timeout = std::time::Duration::from_millis(params.timeout_ms.unwrap_or(120_000));
    let mut child = match tokio::process::Command::new(program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            return tack_ext::rpc3::ExecRunResult {
                stdout: String::new(),
                stderr: e.to_string(),
                code: -1,
            };
        }
    };
    let pid = child.id().unwrap_or(0);
    // Drain both pipes concurrently: a child that fills a pipe buffer
    // blocks on write and would otherwise hang until the timeout.
    let mut stdout = child.stdout.take().expect("stdout piped");
    let mut stderr = child.stderr.take().expect("stderr piped");
    let out_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf).await;
        buf
    });
    let err_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf).await;
        buf
    });
    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => tack_ext::rpc3::ExecRunResult {
            stdout: String::from_utf8_lossy(&out_task.await.unwrap_or_default()).to_string(),
            stderr: String::from_utf8_lossy(&err_task.await.unwrap_or_default()).to_string(),
            code: status.code().unwrap_or(-1),
        },
        Ok(Err(e)) => tack_ext::rpc3::ExecRunResult {
            stdout: String::new(),
            stderr: e.to_string(),
            code: -1,
        },
        Err(_) => {
            // Timeout: a dropped wait-future leaves the child RUNNING. Kill
            // the whole tree (the shell may have spawned grandchildren),
            // then wait to reap it — no stray plugin processes, no zombie.
            tack_tools::shell::kill_process_tree(pid);
            let _ = child.wait().await;
            tack_ext::rpc3::ExecRunResult {
                stdout: String::new(),
                stderr: format!("exec timed out after {}ms", timeout.as_millis()),
                code: -1,
            }
        }
    }
}

/// Headless host services: no terminal, no session owner. `mode` is the
/// run-mode label ("print" | "rpc" | "acp" | "remote") used in error
/// messages.
pub struct HeadlessExtServices {
    mode: &'static str,
    session_control: HeadlessSessionControl,
    /// Project trust: `exec/run` is only honored for trusted contexts.
    trusted: bool,
    /// Provider bridge state (connections, stream sinks, registrations).
    bridge_state: Arc<crate::ext_provider_bridge::ProviderBridgeState>,
    /// "remote" mode only: plugin-initiated UI (widgets, dialogs) is
    /// routed to connected clients through this bridge instead of
    /// degrading (see remote/ext_bridge.rs).
    remote: Option<Arc<crate::remote::ext_bridge::RemoteExtBridge>>,
}

impl std::fmt::Debug for HeadlessExtServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeadlessExtServices")
            .field("mode", &self.mode)
            .field("trusted", &self.trusted)
            .finish()
    }
}

impl HeadlessExtServices {
    pub fn new(
        mode: &'static str,
        trusted: bool,
        bridge_state: Arc<crate::ext_provider_bridge::ProviderBridgeState>,
    ) -> Arc<Self> {
        Arc::new(HeadlessExtServices {
            mode,
            session_control: HeadlessSessionControl::default(),
            trusted,
            bridge_state,
            remote: None,
        })
    }

    /// "remote" mode: plugin UI crosses to connected clients over the
    /// protocol (`ext_dialog_request` / `ext_widget_update` events).
    pub fn new_with_remote(
        mode: &'static str,
        trusted: bool,
        bridge_state: Arc<crate::ext_provider_bridge::ProviderBridgeState>,
        remote: Arc<crate::remote::ext_bridge::RemoteExtBridge>,
    ) -> Arc<Self> {
        Arc::new(HeadlessExtServices {
            mode,
            session_control: HeadlessSessionControl::default(),
            trusted,
            bridge_state,
            remote: Some(remote),
        })
    }

    pub(crate) fn session_control(&self) -> HeadlessSessionControl {
        self.session_control.clone()
    }

    /// Plugin `ui/select`/`ui/confirm`/`ui/input` in remote mode:
    /// broadcast the dialog to dialog-capable clients and park on the
    /// first answer. Answer mapping matches the TUI dialogs (tui/ext.rs):
    /// cancel → null (confirm → false).
    async fn remote_ui_dialog(
        &self,
        bridge: &crate::remote::ext_bridge::RemoteExtBridge,
        method: &str,
        params: Value,
    ) -> Result<Value, ErrorObject> {
        use crate::remote::ext_bridge::ExtDialogSpec;
        use tack_protocol::schemas::ExtDialogKind;
        // TaggedServices injected the originating plugin id.
        let source = params
            .get("plugin")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let spec = match method {
            "ui/select" => {
                match serde_json::from_value::<tack_ext::rpc3::UiSelectParams>(params) {
                    Ok(parsed) if !parsed.options.is_empty() => ExtDialogSpec {
                        source,
                        kind: ExtDialogKind::Select,
                        title: parsed.title,
                        message: None,
                        options: parsed.options,
                        placeholder: None,
                        fields: Vec::new(),
                    },
                    // Bad params degrade exactly like the TUI dialog.
                    _ => return Ok(Value::Null),
                }
            }
            "ui/confirm" => {
                match serde_json::from_value::<tack_ext::rpc3::UiConfirmParams>(params) {
                    Ok(parsed) => ExtDialogSpec {
                        source,
                        kind: ExtDialogKind::Confirm,
                        title: parsed.title,
                        message: Some(parsed.message),
                        options: Vec::new(),
                        placeholder: None,
                        fields: Vec::new(),
                    },
                    _ => return Ok(Value::Bool(false)),
                }
            }
            _ => match serde_json::from_value::<tack_ext::rpc3::UiInputParams>(params) {
                Ok(parsed) => ExtDialogSpec {
                    source,
                    kind: ExtDialogKind::Input,
                    title: parsed.title,
                    message: None,
                    options: Vec::new(),
                    placeholder: parsed.placeholder,
                    fields: Vec::new(),
                },
                _ => return Ok(Value::Null),
            },
        };
        let answer = bridge
            .ask_dialog(spec)
            .await
            .map_err(|e| service_error(ERR_CAPABILITY_NOT_GRANTED, e))?;
        Ok(match method {
            "ui/confirm" => {
                if answer.cancelled {
                    Value::Bool(false)
                } else {
                    answer.value.unwrap_or(Value::Bool(false))
                }
            }
            _ => {
                if answer.cancelled {
                    Value::Null
                } else {
                    answer.value.unwrap_or(Value::Null)
                }
            }
        })
    }
}

#[async_trait::async_trait]
impl PeerHandler for HeadlessExtServices {
    async fn handle_request(&self, method: &str, params: Value) -> Result<Value, ErrorObject> {
        match method {
            // Fire-and-forget UI primitives degrade to log lines.
            "ui/notify" => {
                let message = params.get("message").and_then(Value::as_str).unwrap_or("");
                tracing::info!(target: "tack_ext::plugin", "notify: {message}");
                Ok(Value::Null)
            }
            "ui/select" | "ui/confirm" | "ui/input" => match &self.remote {
                Some(bridge) => self.remote_ui_dialog(bridge, method, params).await,
                None => Err(service_error(
                    ERR_CAPABILITY_NOT_GRANTED,
                    format!(
                        "{method} needs an interactive terminal; not available in {} mode",
                        self.mode
                    ),
                )),
            },
            "exec/run" => {
                if !self.trusted {
                    return Err(service_error(
                        ERR_POLICY_DENIED,
                        "exec requires project trust",
                    ));
                }
                match serde_json::from_value::<tack_ext::rpc3::ExecRunParams>(params) {
                    Ok(parsed) => {
                        let result = run_ext_exec(&parsed).await;
                        serde_json::to_value(result)
                            .map_err(|e| service_error(ERR_CAPABILITY_NOT_GRANTED, e.to_string()))
                    }
                    Err(e) => Err(service_error(
                        tack_ext::rpc3::ERR_INVALID_PARAMS,
                        format!("bad exec params: {e}"),
                    )),
                }
            }
            "host/registerProvider" => {
                crate::ext_provider_bridge::handle_register_provider(&self.bridge_state, params)
                    .await
            }
            "session/appendEntry" => {
                let Some(appender) = self.session_control.appender() else {
                    return Err(service_error(
                        ERR_METHOD_NOT_FOUND,
                        format!("{method} is not available in {} mode", self.mode),
                    ));
                };
                let custom_type = params
                    .get("customType")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        service_error(
                            tack_ext::rpc3::ERR_INVALID_PARAMS,
                            "session/appendEntry needs a non-empty {customType}",
                        )
                    })?;
                let data = params.get("data").cloned();
                appender
                    .append_entry(custom_type.to_string(), data)
                    .await
                    .map_err(|e| service_error(tack_ext::rpc3::ERR_INTERNAL, e))?;
                Ok(Value::Null)
            }
            "session/appendUsage" => {
                let Some(appender) = self.session_control.appender() else {
                    return Err(service_error(
                        ERR_METHOD_NOT_FOUND,
                        format!("{method} is not available in {} mode", self.mode),
                    ));
                };
                let record = validate_session_usage(params)
                    .map_err(|e| service_error(tack_ext::rpc3::ERR_INVALID_PARAMS, e))?;
                // The appender may lock its session for the synchronous
                // append, but must release that lock before emitting to its
                // mode's clients. No session/manager lock crosses this
                // plugin request boundary.
                appender
                    .append_usage(record)
                    .await
                    .map_err(|e| service_error(tack_ext::rpc3::ERR_INTERNAL, e))?;
                Ok(Value::Null)
            }
            other => Err(service_error(
                ERR_METHOD_NOT_FOUND,
                format!("{other} is not available in {} mode", self.mode),
            )),
        }
    }

    async fn handle_notification(&self, method: &str, payload: Value) {
        match method {
            "logs/emit" => {
                let level = payload
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info");
                let message = payload.get("message").and_then(Value::as_str).unwrap_or("");
                match level {
                    "error" => tracing::error!(target: "tack_ext::plugin", "{message}"),
                    "warn" | "warning" => tracing::warn!(target: "tack_ext::plugin", "{message}"),
                    "debug" => tracing::debug!(target: "tack_ext::plugin", "{message}"),
                    _ => tracing::info!(target: "tack_ext::plugin", "{message}"),
                }
            }
            "warnings/emit" => {
                let message = payload.get("message").and_then(Value::as_str).unwrap_or("");
                tracing::warn!(target: "tack_ext::plugin", "plugin warning: {message}");
            }
            // widgets/update: plain headless modes accept and ignore
            // widget state (widgets are best-effort UI, never
            // load-bearing). Remote mode applies it to the shared manager
            // and broadcasts `ext_widget_update` to widget-capable
            // clients. The `plugin` field was injected by TaggedServices
            // (widget ids are only unique per plugin).
            "widgets/update" => {
                if let Some(bridge) = &self.remote {
                    let plugin = payload
                        .get("plugin")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    match serde_json::from_value::<tack_ext::rpc3::WidgetUpdateParams>(payload) {
                        Ok(update) => {
                            bridge
                                .apply_widget_update(
                                    &plugin,
                                    &update.id,
                                    update.state,
                                    update.visible,
                                )
                                .await;
                        }
                        Err(e) => tracing::warn!("bad widgets/update payload: {e}"),
                    }
                }
            }
            "provider/streamEvent" => {
                let plugin = payload
                    .get("plugin")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                self.bridge_state.route_stream_event(&plugin, payload);
            }
            "provider/event" => {
                let plugin = payload
                    .get("plugin")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                self.bridge_state.route_provider_event(&plugin, payload);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[derive(Default)]
    struct RecordingAppender {
        calls: std::sync::Mutex<Vec<(String, Option<Value>)>>,
        usage_calls: std::sync::Mutex<Vec<SessionUsageRecord>>,
    }

    fn usage_json() -> Value {
        serde_json::json!({
            "input": 10,
            "output": 20,
            "cacheRead": 30,
            "cacheWrite": 40,
            "totalTokens": 100,
            "cost": {"input": 0.1, "output": 0.2, "cacheRead": 0.3, "cacheWrite": 0.4, "total": 1.0}
        })
    }

    #[async_trait::async_trait]
    impl HeadlessSessionEntryAppender for RecordingAppender {
        async fn append_entry(
            &self,
            custom_type: String,
            data: Option<Value>,
        ) -> Result<(), String> {
            self.calls.lock().unwrap().push((custom_type, data));
            Ok(())
        }

        async fn append_usage(&self, record: SessionUsageRecord) -> Result<(), String> {
            self.usage_calls.lock().unwrap().push(record);
            Ok(())
        }
    }

    #[tokio::test]
    async fn exec_requires_trust() {
        let services = HeadlessExtServices::new(
            "print",
            false,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        let err = services
            .handle_request("exec/run", serde_json::json!({"command": "echo hi"}))
            .await
            .unwrap_err();
        assert_eq!(err.code, ERR_POLICY_DENIED);
    }

    #[tokio::test]
    async fn exec_runs_inline_when_trusted() {
        let services = HeadlessExtServices::new(
            "print",
            true,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        let value = services
            .handle_request(
                "exec/run",
                serde_json::json!({"command": "echo hi", "timeoutMs": 5000}),
            )
            .await
            .unwrap();
        assert_eq!(value["code"], 0);
        assert!(value["stdout"].as_str().unwrap().contains("hi"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn exec_timeout_kills_the_child() {
        // A timed-out exec must not leave the shell (or its children)
        // running — the timeout branch kills the process tree and reaps it.
        let services = HeadlessExtServices::new(
            "print",
            true,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        let started = std::time::Instant::now();
        let value = services
            .handle_request(
                "exec/run",
                serde_json::json!({"command": "sleep 60", "timeoutMs": 300}),
            )
            .await
            .unwrap();
        assert_eq!(value["code"], -1);
        assert!(
            value["stderr"].as_str().unwrap().contains("timed out"),
            "{value}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "timeout must return promptly (kill + reap), not after the command"
        );
    }

    #[tokio::test]
    async fn interactive_ui_is_capability_not_granted() {
        let services = HeadlessExtServices::new(
            "rpc",
            true,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        for method in ["ui/select", "ui/confirm", "ui/input"] {
            let err = services
                .handle_request(method, serde_json::json!({}))
                .await
                .unwrap_err();
            assert_eq!(err.code, ERR_CAPABILITY_NOT_GRANTED, "{method}");
            assert!(err.message.contains("rpc mode"), "{method}: {err:?}");
        }
        // notify degrades silently.
        services
            .handle_request("ui/notify", serde_json::json!({"message": "hi"}))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn session_control_is_method_not_found() {
        let services = HeadlessExtServices::new(
            "acp",
            true,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        let err = services
            .handle_request("session/sendUserMessage", serde_json::json!({"text": "x"}))
            .await
            .unwrap_err();
        assert_eq!(err.code, ERR_METHOD_NOT_FOUND);
        assert!(err.message.contains("acp mode"), "{err:?}");
        let err = services
            .handle_request("snapshot/get", serde_json::json!({}))
            .await
            .unwrap_err();
        assert_eq!(err.code, ERR_METHOD_NOT_FOUND);
        let err = services
            .handle_request(
                "session/appendEntry",
                serde_json::json!({"customType": "marker"}),
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, ERR_METHOD_NOT_FOUND);
        let err = services
            .handle_request(
                "session/appendUsage",
                serde_json::json!({"kind": "subagent", "provider": "p", "model": "m", "usage": usage_json()}),
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, ERR_METHOD_NOT_FOUND);
    }

    #[tokio::test]
    async fn append_entry_uses_the_late_bound_session_owner() {
        let services = HeadlessExtServices::new(
            "print",
            true,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        let appender = Arc::new(RecordingAppender::default());
        services.session_control().set_appender(appender.clone());

        let err = services
            .handle_request("session/appendEntry", serde_json::json!({"data": 1}))
            .await
            .unwrap_err();
        assert_eq!(err.code, tack_ext::rpc3::ERR_INVALID_PARAMS);

        let result = services
            .handle_request(
                "session/appendEntry",
                serde_json::json!({"customType": "marker", "data": {"reason": "startup"}}),
            )
            .await
            .unwrap();
        assert_eq!(result, Value::Null);
        assert_eq!(
            *appender.calls.lock().unwrap(),
            vec![(
                "marker".to_string(),
                Some(serde_json::json!({"reason": "startup"}))
            )]
        );
    }

    #[tokio::test]
    async fn append_usage_validates_and_uses_the_late_bound_session_owner() {
        let services = HeadlessExtServices::new(
            "print",
            true,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        let appender = Arc::new(RecordingAppender::default());
        services.session_control().set_appender(appender.clone());

        for params in [
            serde_json::json!({"kind": "", "provider": "p", "model": "m", "usage": usage_json()}),
            serde_json::json!({"kind": "subagent", "provider": " ", "model": "m", "usage": usage_json()}),
            serde_json::json!({"kind": "subagent", "provider": "p", "model": "m", "usage": null}),
            serde_json::json!({"kind": "subagent", "provider": "p", "model": "m", "usage": {"input": -1}}),
        ] {
            let err = services
                .handle_request("session/appendUsage", params.clone())
                .await
                .unwrap_err();
            assert_eq!(err.code, tack_ext::rpc3::ERR_INVALID_PARAMS, "{params}");
        }
        assert!(appender.usage_calls.lock().unwrap().is_empty());

        let result = services
            .handle_request(
                "session/appendUsage",
                serde_json::json!({
                    "kind": "subagent",
                    "provider": "openai",
                    "model": "child-model",
                    "usage": usage_json(),
                    "note": "reviewer"
                }),
            )
            .await
            .unwrap();
        assert_eq!(result, Value::Null);
        let calls = appender.usage_calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].kind, "subagent");
        assert_eq!(calls[0].provider, "openai");
        assert_eq!(calls[0].model, "child-model");
        assert_eq!(calls[0].usage.input, 10);
        assert_eq!(calls[0].usage.output, 20);
        assert_eq!(calls[0].usage.total_tokens, 100);
        assert_eq!(calls[0].usage.cost.total, 1.0);
        assert_eq!(calls[0].note.as_deref(), Some("reviewer"));
    }

    #[tokio::test]
    async fn shared_session_appender_persists_usage_without_context_messages() {
        let tmp = tempfile::tempdir().unwrap();
        let session = Arc::new(tokio::sync::Mutex::new(
            tack_session::SessionManager::in_memory(tmp.path()),
        ));
        session
            .lock()
            .await
            .append_message(tack_agent_core::AgentMessage::user("parent"))
            .unwrap();
        let context_len = session.lock().await.build_session_context().messages.len();
        let appender = SharedSessionEntryAppender::new(session.clone());
        appender
            .append_usage(SessionUsageRecord {
                kind: "subagent".into(),
                provider: "child-provider".into(),
                model: "child-model".into(),
                usage: tack_ai::Usage {
                    input: 10,
                    output: 5,
                    total_tokens: 15,
                    ..Default::default()
                },
                note: None,
                attribution: None,
            })
            .await
            .unwrap();
        let session = session.lock().await;
        assert_eq!(session.session_totals().total_tokens, 15);
        assert_eq!(session.build_session_context().messages.len(), context_len);
    }

    /// P7a: provider registration is mode-independent — headless modes
    /// route `host/registerProvider` to the shared handler. The plain
    /// (non-bridge) path is capability-gated like the bridge path: real
    /// plugin traffic is tagged by TaggedServices, so an untagged request
    /// (no plugin attribution) is rejected; the granted-capability happy
    /// path is covered end-to-end in `tests/provider_bridge_tests.rs`.
    #[tokio::test]
    async fn register_provider_is_capability_gated_headless() {
        let services = HeadlessExtServices::new(
            "print",
            true,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        let spec = serde_json::json!({
            "provider": {
                "id": "headless-shim",
                "baseUrl": "http://localhost:9/v1",
                "api": "openai-completions",
                "models": [{"id": "shim-model"}]
            }
        });
        let err = services
            .handle_request("host/registerProvider", spec)
            .await
            .unwrap_err();
        assert_eq!(err.code, tack_ext::rpc3::ERR_INTERNAL, "{err:?}");
        assert!(
            !tack_ai::providers::runtime_providers()
                .iter()
                .any(|p| p.id == "headless-shim"),
            "an unattributed plain registration must not land"
        );
    }

    /// A bridge registration without a live plugin connection and without
    /// the declared capability is rejected (capability gating).
    #[tokio::test]
    async fn register_bridge_provider_requires_a_serving_plugin() {
        let services = HeadlessExtServices::new(
            "rpc",
            true,
            crate::ext_provider_bridge::ProviderBridgeState::shared(),
        );
        let spec = serde_json::json!({
            "plugin": "ghost@user",
            "provider": {"id": "ghost-bridge", "bridge": true, "models": [{"id": "m"}]}
        });
        let err = services
            .handle_request("host/registerProvider", spec)
            .await
            .unwrap_err();
        assert_eq!(err.code, tack_ext::rpc3::ERR_PLUGIN_UNAVAILABLE);
    }
}
