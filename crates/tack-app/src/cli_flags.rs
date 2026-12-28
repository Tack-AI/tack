//! Shared CLI flag bundle (TS `cli/args.ts` parity) and the helpers that
//! apply them: session resolution, tool filtering, resource toggles.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use tack_agent_core::{AgentTool, MissingToolError};
use tack_session::SessionManager;

/// The built-in coding tools (for --no-builtin-tools / --tools filtering).
pub const BUILTIN_TOOL_NAMES: &[&str] = &[
    "read",
    "bash",
    "powershell",
    "bash_output",
    "bash_wait",
    "kill_shell",
    "edit",
    "write",
    "grep",
    "find",
    "ls",
    "web_fetch",
    "web_search",
    "subagent",
    "todo",
    "memory",
    "lsp",
    "ask_codebuddy",
    "ask_user",
    "session_search",
];

/// CLI flags shared by the print and TUI paths.
#[derive(Clone, Debug, Default)]
pub struct CliFlags {
    /// Open the session picker (TUI).
    pub resume: bool,
    /// Session file path or partial session id.
    pub session: Option<String>,
    /// Exact session id (created if missing).
    pub session_id: Option<String>,
    /// Fork a session file/partial id into a new session.
    pub fork: Option<String>,
    /// Session display name.
    pub name: Option<String>,
    /// Don't persist the session.
    pub no_session: bool,
    /// Scoped-models list for ctrl+p cycling.
    pub models: Vec<String>,
    /// Tool allowlist or `+name`/`-name` modifiers (empty = all).
    pub tools: Vec<String>,
    pub exclude_tools: Vec<String>,
    pub no_tools: bool,
    /// Disable config-file MCP servers for this run.
    pub no_mcp: bool,
    pub no_builtin_tools: bool,
    pub no_skills: bool,
    pub no_context_files: bool,
    pub no_prompt_templates: bool,
    pub no_themes: bool,
    /// Print output as JSONL events.
    pub mode_json: bool,
    pub tui_mode: Option<String>,
    pub use_theme: Option<String>,
    /// Appended to the system prompt (file contents when a path exists).
    pub append_system_prompt: Vec<String>,
    /// Extra skill directories to load.
    pub skill_paths: Vec<PathBuf>,
    /// Additional working directories (multi-root sessions).
    pub add_dirs: Vec<PathBuf>,
    /// Copy the session file here when the run/session ends.
    pub export: Option<PathBuf>,
    /// Block non-LLM network access (gist share, OAuth login flows).
    pub offline: bool,
    /// Project trust override (approve/no-approve).
    pub approve: Option<bool>,
}

/// Open (or create) the session described by the flags. Precedence:
/// no-session > --session > --session-id > --fork > continue > create.
/// `backend` comes from settings.sessionBackend (jsonl default).
///
/// Sessions are opened FOR CONTINUATION here (TUI, print mode), so any
/// tool calls left dangling by an interrupted previous run are repaired
/// (`SessionManager::repair_dangling_tool_calls`).
pub fn open_session_for_flags(
    cwd: &std::path::Path,
    session_dir: Option<PathBuf>,
    continue_session: bool,
    flags: &CliFlags,
    backend: tack_session::SessionBackend,
) -> Result<SessionManager> {
    let mut session =
        open_session_for_flags_inner(cwd, session_dir, continue_session, flags, backend)?;
    match session.repair_dangling_tool_calls() {
        Ok(0) => {}
        Ok(n) => tracing::info!("repaired {n} dangling tool call(s) from an interrupted run"),
        Err(e) => tracing::warn!("failed to repair dangling tool calls: {e}"),
    }
    Ok(session)
}

fn open_session_for_flags_inner(
    cwd: &std::path::Path,
    session_dir: Option<PathBuf>,
    continue_session: bool,
    flags: &CliFlags,
    backend: tack_session::SessionBackend,
) -> Result<SessionManager> {
    if flags.no_session {
        return Ok(SessionManager::in_memory(cwd));
    }
    let dir = session_dir.unwrap_or_else(|| {
        tack_session::default_session_dir(cwd, &tack_session::default_agent_dir())
    });
    if let Some(arg) = &flags.session {
        if backend == tack_session::SessionBackend::Sqlite {
            return SessionManager::open_sqlite(arg, &dir).map_err(anyhow::Error::from);
        }
        let path = tack_session::resolve_session_arg(arg, &dir)
            .with_context(|| format!("no session file/unique id prefix matching {arg:?}"))?;
        return SessionManager::open(&path, Some(dir)).map_err(anyhow::Error::from);
    }
    if let Some(id) = &flags.session_id {
        if backend == tack_session::SessionBackend::Sqlite {
            return match SessionManager::open_sqlite(id, &dir) {
                Ok(session) => Ok(session),
                Err(_) => {
                    SessionManager::create_with_id_and_backend(cwd, Some(dir), id.clone(), backend)
                        .map_err(anyhow::Error::from)
                }
            };
        }
        // Exact-ID lookup reads only each session file's header line
        // instead of deserializing every transcript body (pi #9440).
        let existing = tack_session::find_session_by_id(&dir, id);
        if let Some(path) = existing {
            return SessionManager::open(&path, Some(dir)).map_err(anyhow::Error::from);
        }
        return SessionManager::create_with_id(cwd, Some(dir), id.clone())
            .map_err(anyhow::Error::from);
    }
    if let Some(arg) = &flags.fork {
        if backend == tack_session::SessionBackend::Sqlite {
            return SessionManager::fork_from_sqlite(arg, cwd, &dir).map_err(anyhow::Error::from);
        }
        let path = tack_session::resolve_session_arg(arg, &dir)
            .with_context(|| format!("no session file/unique id prefix matching {arg:?}"))?;
        return SessionManager::fork_from(&path, cwd).map_err(anyhow::Error::from);
    }
    if continue_session {
        if backend == tack_session::SessionBackend::Sqlite
            && let Some(session) = SessionManager::continue_recent_sqlite(&dir)?
        {
            return Ok(session);
        }
        return SessionManager::continue_recent(cwd, Some(dir)).map_err(anyhow::Error::from);
    }
    match backend {
        tack_session::SessionBackend::Sqlite | tack_session::SessionBackend::JsonlV4 => {
            SessionManager::create_with_backend(cwd, Some(dir), backend)
                .map_err(anyhow::Error::from)
        }
        tack_session::SessionBackend::Jsonl => {
            SessionManager::create_with_backend(cwd, Some(dir), tack_session::SessionBackend::Jsonl)
                .map_err(anyhow::Error::from)
        }
    }
}

/// (active, deferred-pool) pair from split_for_tool_search.
pub type ToolSplit = (Vec<Arc<dyn AgentTool>>, Vec<Arc<dyn AgentTool>>);

/// Split tools for client-side tool search. Two routes into the deferred
/// pool (invisible to the model until `tool_search` activates them — the
/// loadout change is recorded as a transcript system message):
///
/// 1. Explicit: tools whose mcp.json entry sets `exposure: "deferred"`
///    (or `toolExposure` selects it) carry `starts_deferred`. These defer
///    regardless of the threshold.
/// 2. Legacy threshold (settings `mcpDeferThreshold`, 0 = off): with NO
///    explicit deferrals and the total tool count over the threshold,
///    every `mcp__*` tool defers. Configuring any exposure opts out of
///    the blanket rule so per-server choices stay predictable.
///
/// Returns (active_tools, deferred_pool).
pub fn split_for_tool_search(tools: Vec<Arc<dyn AgentTool>>, threshold: usize) -> ToolSplit {
    let (mut deferred, mut active): (Vec<_>, Vec<_>) =
        tools.into_iter().partition(|t| t.starts_deferred());
    if deferred.is_empty() && threshold > 0 && active.len() > threshold {
        let (mcp_tools, rest): (Vec<_>, Vec<_>) = active
            .into_iter()
            .partition(|t| t.name().starts_with("mcp__"));
        deferred = mcp_tools;
        active = rest;
    }
    if deferred.is_empty() {
        return (active, Vec::new());
    }
    let pool_entries: Vec<tack_tools::tool_search::PoolEntry> = deferred
        .iter()
        .map(|t| tack_tools::tool_search::PoolEntry {
            name: t.name().to_string(),
            description: t.description().to_string(),
        })
        .collect();
    active.push(Arc::new(tack_tools::tool_search::ToolSearchTool::new(
        pool_entries,
    )));
    (active, deferred)
}

pub type SharedToolPool = Arc<std::sync::Mutex<Vec<Arc<dyn AgentTool>>>>;

/// Variant of [`split_for_tool_search`] with a live deferred source. The
/// source is awaited by tool_search itself; the returned shared pool is
/// replaced after each snapshot and is what `AgentLoopConfig` activates from.
pub fn split_for_tool_search_dynamic(
    tools: Vec<Arc<dyn AgentTool>>,
    threshold: usize,
    source: Option<Arc<dyn tack_tools::tool_search::DeferredPoolSource>>,
) -> (ToolSplit, Option<SharedToolPool>) {
    let (mut active, pool) = split_for_tool_search(tools, threshold);
    let Some(source) = source else {
        return ((active, pool), None);
    };
    let shared = Arc::new(std::sync::Mutex::new(pool.clone()));
    active.retain(|tool| tool.name() != "tool_search");
    active.push(Arc::new(
        tack_tools::tool_search::ToolSearchTool::new_dynamic(
            pool.iter()
                .map(|tool| tack_tools::tool_search::PoolEntry {
                    name: tool.name().to_string(),
                    description: tool.description().to_string(),
                })
                .collect(),
            source,
            shared.clone(),
        ),
    ));
    ((active, pool), Some(shared))
}

/// Explain how to reach a tool the model called before declaring it. The
/// static names are snapshotted for the run; the dynamic pool is read at the
/// call so asynchronously connected MCP tools get the same guidance. This
/// hook only changes the diagnostic: activation remains exclusively the
/// result of an explicit `tool_search` execution.
pub fn deferred_tool_missing_error(
    tool_pool: &[Arc<dyn AgentTool>],
    dynamic_tool_pool: &Option<SharedToolPool>,
) -> Option<MissingToolError> {
    if tool_pool.is_empty() && dynamic_tool_pool.is_none() {
        return None;
    }
    let static_names: std::collections::HashSet<String> = tool_pool
        .iter()
        .map(|tool| tool.name().to_string())
        .collect();
    let dynamic_tool_pool = dynamic_tool_pool.clone();
    Some(Arc::new(move |call| {
        let name = call.tool_name;
        let statically_known = static_names.contains(name);
        let dynamically_known = dynamic_tool_pool.as_ref().is_some_and(|pool| {
            pool.lock()
                .unwrap_or_else(|error| error.into_inner())
                .iter()
                .any(|tool| tool.name() == name)
        });
        (statically_known || dynamically_known).then(|| {
            format!(
                "Tool {name} is not available as a direct tool call: \
                 call tool_search first to activate it"
            )
        })
    }))
}

/// System-prompt section listing deferred MCP servers (pi's `mcp_servers`
/// section): the model must know these servers exist and that
/// `tool_search` reaches their tools, or deferred tools are
/// undiscoverable. Appended to the system prompt whenever the pool is
/// non-empty.
pub fn deferred_mcp_prompt_section(tool_pool: &[Arc<dyn AgentTool>]) -> String {
    deferred_mcp_prompt_section_with_servers(tool_pool, &[])
}

/// Config-aware form of [`deferred_mcp_prompt_section`]. `pending_servers`
/// lists deferred servers that have not finished connecting yet, so they are
/// still discoverable without fabricating tool names or schemas.
pub fn deferred_mcp_prompt_section_with_servers(
    tool_pool: &[Arc<dyn AgentTool>],
    pending_servers: &[String],
) -> String {
    if tool_pool.is_empty() && pending_servers.is_empty() {
        return String::new();
    }
    let mut by_server: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for tool in tool_pool {
        let server = tool
            .name()
            .strip_prefix("mcp__")
            .and_then(|rest| rest.split_once("__").map(|(server, _)| server))
            .unwrap_or("other");
        *by_server.entry(server.to_string()).or_default() += 1;
    }
    let mut section = String::from(
        "\n\n# Deferred MCP tools\n\
         The MCP servers below are configured, but their tools are NOT declared in your \
         tool set. When a task needs them, call the `tool_search` tool with what you \
         want to do (e.g. \"create an issue\"). tool_search waits for any deferred \
         server still connecting; matching tools become callable immediately after \
         it returns.\n",
    );
    for (server, count) in &by_server {
        section.push_str(&format!("- {server} ({count} tools)\n"));
    }
    for server in pending_servers {
        if !by_server.contains_key(server) {
            section.push_str(&format!("- {server} (connecting on demand)\n"));
        }
    }
    section
}

/// Remove tools owned by disabled features (settings `features.*`). A
/// disabled feature's tools are never registered — the model cannot see
/// them (no schema, no snippet in the system prompt).
pub fn filter_feature_tools(
    tools: Vec<Arc<dyn AgentTool>>,
    features: &crate::settings::FeatureFlags,
) -> Vec<Arc<dyn AgentTool>> {
    tools
        .into_iter()
        .filter(|t| match t.name() {
            "lsp" => features.lsp,
            "memory" => features.memory,
            "bash_output" | "bash_wait" | "kill_shell" => features.background_tasks,
            _ => true,
        })
        .collect()
}

/// Is this tool selection entry a `+name`/`-name` modifier?
pub fn is_tool_modifier(entry: &str) -> bool {
    entry.len() > 1 && (entry.starts_with('+') || entry.starts_with('-'))
}

/// pi's CLI validation for `--tools`: a list is either an allowlist or a
/// pure modifier list; `*` belongs to allowlists, never to modifiers.
pub fn tool_list_error(entries: &[String]) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let modifiers = entries.iter().any(|entry| is_tool_modifier(entry));
    let plain = entries.iter().any(|entry| !is_tool_modifier(entry));
    if modifiers && plain {
        return Some(
            "tool names cannot be mixed with +name/-name modifiers; use one form".to_string(),
        );
    }
    if modifiers && entries.iter().any(|entry| entry.contains('*')) {
        return Some("+name/-name modifiers take exact tool names, not patterns".to_string());
    }
    None
}

fn pure_tool_modifiers(entries: &[String]) -> bool {
    !entries.is_empty() && entries.iter().all(|entry| is_tool_modifier(entry))
}

fn tool_name_matches(pattern: &str, name: &str) -> bool {
    tack_tools::mcp::star_match(pattern, name)
}

fn is_mcp_tool_name(name: &str) -> bool {
    name.starts_with("mcp__")
}

/// Mark an MCP tool preserved by a non-MCP `--tools` allowlist as
/// search-only. Registration keeps it reachable for tool_search, but it is
/// not declared directly to the model (pi's `_isActivatable` distinction).
struct ForcedDeferredTool {
    inner: Arc<dyn AgentTool>,
}

#[async_trait::async_trait]
impl AgentTool for ForcedDeferredTool {
    fn name(&self) -> &'static str {
        self.inner.name()
    }
    fn label(&self) -> &str {
        self.inner.label()
    }
    fn description(&self) -> &str {
        self.inner.description()
    }
    fn parameters_schema(&self) -> serde_json::Value {
        self.inner.parameters_schema()
    }
    fn execution_mode(&self) -> tack_agent_core::ToolExecutionMode {
        self.inner.execution_mode()
    }
    fn constrained_sampling(&self) -> Option<tack_ai::constrained_sampling::ConstrainedSampling> {
        self.inner.constrained_sampling()
    }
    fn prepare_arguments(&self, args: serde_json::Value) -> serde_json::Value {
        self.inner.prepare_arguments(args)
    }
    fn available_for_provider(&self, provider: &str) -> bool {
        self.inner.available_for_provider(provider)
    }
    fn starts_deferred(&self) -> bool {
        true
    }
    fn validate_arguments(&self, args: &serde_json::Value) -> Result<(), String> {
        self.inner.validate_arguments(args)
    }
    async fn execute(
        &self,
        tool_call_id: &str,
        params: serde_json::Value,
        cancel: tokio_util::sync::CancellationToken,
        on_update: &(dyn Fn(tack_agent_core::AgentToolResult) + Send + Sync),
    ) -> Result<tack_agent_core::AgentToolResult, String> {
        self.inner
            .execute(tool_call_id, params, cancel, on_update)
            .await
    }
}

/// Apply --no-tools/--no-builtin-tools/--no-mcp/--tools/--exclude-tools to a
/// tool set. Allowlists and exclusions accept `*` patterns. A non-MCP
/// allowlist preserves MCP registrations as deferred tools instead of
/// accidentally clearing every configured server (upstream #04b97ef00).
pub fn filter_tools(tools: Vec<Arc<dyn AgentTool>>, flags: &CliFlags) -> Vec<Arc<dyn AgentTool>> {
    if flags.no_tools {
        return Vec::new();
    }
    let modifier_mode = pure_tool_modifiers(&flags.tools);
    let removed_modifiers: std::collections::HashSet<&str> = if modifier_mode {
        flags
            .tools
            .iter()
            .filter_map(|entry| entry.strip_prefix('-'))
            .collect()
    } else {
        std::collections::HashSet::new()
    };
    let allowlist_filters_mcp = flags.tools.is_empty()
        || flags
            .tools
            .iter()
            .any(|pattern| pattern.starts_with("mcp__"));

    tools
        .into_iter()
        .filter_map(|tool| {
            let name = tool.name();
            if flags.no_mcp && is_mcp_tool_name(name) {
                return None;
            }
            if flags.no_builtin_tools && BUILTIN_TOOL_NAMES.contains(&name) {
                return None;
            }
            if flags
                .exclude_tools
                .iter()
                .any(|pattern| tool_name_matches(pattern, name))
            {
                return None;
            }
            if modifier_mode {
                return (!removed_modifiers.contains(name)).then_some(tool);
            }
            if flags.tools.is_empty()
                || flags
                    .tools
                    .iter()
                    .any(|pattern| tool_name_matches(pattern, name))
            {
                return Some(tool);
            }
            if is_mcp_tool_name(name) && !allowlist_filters_mcp {
                return Some(Arc::new(ForcedDeferredTool { inner: tool }) as Arc<dyn AgentTool>);
            }
            None
        })
        .collect()
}

fn apply_tool_modifiers(
    mut tools: Vec<Arc<dyn AgentTool>>,
    modifiers: &[String],
    services: &tack_tools::ToolServices,
) -> Vec<Arc<dyn AgentTool>> {
    let mut builtin_catalog: Option<Vec<Arc<dyn AgentTool>>> = None;
    for modifier in modifiers {
        let Some((sign, name)) = modifier.split_at_checked(1) else {
            continue;
        };
        match sign {
            "-" => tools.retain(|tool| tool.name() != name),
            "+" => {
                if tools.iter().any(|tool| tool.name() == name) {
                    continue;
                }
                if name == "powershell" {
                    tools.push(Arc::new(tack_tools::powershell::PowerShellTool::new(
                        services.clone(),
                    )));
                    continue;
                }
                if BUILTIN_TOOL_NAMES.contains(&name) {
                    let catalog = builtin_catalog
                        .get_or_insert_with(|| tack_tools::create_coding_tools(services));
                    if let Some(tool) = catalog.iter().find(|tool| tool.name() == name) {
                        tools.push(tool.clone());
                        continue;
                    }
                }
                tracing::warn!("unknown +{name} tool modifier ignored");
            }
            _ => {}
        }
    }
    tools
}

/// Apply CLI `+name`/`-name` modifiers after settings defaults. Pure
/// modifiers amend the effective set instead of replacing it (upstream
/// `--tools +name` semantics); plain allowlists were already handled by
/// [`filter_tools`].
pub fn apply_cli_tool_modifiers(
    tools: Vec<Arc<dyn AgentTool>>,
    flags: &CliFlags,
    services: &tack_tools::ToolServices,
) -> Vec<Arc<dyn AgentTool>> {
    if pure_tool_modifiers(&flags.tools) {
        apply_tool_modifiers(tools, &flags.tools, services)
    } else {
        tools
    }
}

/// settings.defaultTools: built-in tool allowlist (MCP/extension tools
/// unaffected) plus opt-in registration of the optional `powershell` tool.
///
/// TS parity (sdk.ts): the active built-ins are exactly `defaultTools` when
/// set, `read/bash/edit/write` otherwise — so the PowerShell tool is OFF by
/// default and appears only when explicitly listed. Like TS, registration is
/// platform-independent: off-Windows the tool is created but its execution
/// fails with "only available on Windows".
pub fn apply_default_tools(
    tools: Vec<Arc<dyn AgentTool>>,
    default_tools: &[String],
    services: &tack_tools::ToolServices,
) -> Vec<Arc<dyn AgentTool>> {
    if default_tools.is_empty() {
        return tools;
    }
    if pure_tool_modifiers(default_tools) {
        return apply_tool_modifiers(tools, default_tools, services);
    }
    let mut tools: Vec<Arc<dyn AgentTool>> = tools
        .into_iter()
        .filter(|t| {
            !BUILTIN_TOOL_NAMES.contains(&t.name()) || default_tools.iter().any(|d| d == t.name())
        })
        .collect();
    if default_tools.iter().any(|d| d == "powershell")
        && !tools.iter().any(|t| t.name() == "powershell")
    {
        tools.push(Arc::new(tack_tools::powershell::PowerShellTool::new(
            services.clone(),
        )));
    }
    tools
}

/// Copy the persisted session file to the --export path (no-op for in-memory
/// sessions or when already at that path).
pub fn export_session_file(session: &SessionManager, target: &std::path::Path) -> Result<()> {
    let Some(source) = session.session_file() else {
        anyhow::bail!("session is not persisted (--no-session); nothing to export");
    };
    if source != target {
        std::fs::copy(source, target).with_context(|| format!("export to {}", target.display()))?;
    }
    Ok(())
}

/// Apply the session name (--name) after opening/creating.
pub fn apply_session_name(session: &mut SessionManager, name: &Option<String>) {
    if let Some(name) = name
        && !name.trim().is_empty()
        && let Err(e) = session.append_session_info(Some(name.trim().to_string()))
    {
        tracing::warn!("failed to set session name: {e}");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn names(tools: &[Arc<dyn AgentTool>]) -> Vec<&str> {
        tools.iter().map(|t| t.name()).collect()
    }

    /// TS sdk.ts: active built-ins are exactly `defaultTools` when set; the
    /// optional powershell tool is off by default and registered (on any
    /// platform) only when explicitly listed.
    #[test]
    fn default_tools_gates_powershell() {
        let services = tack_tools::default_services(std::env::current_dir().unwrap());
        let base = tack_tools::create_coding_tools(&services);
        assert!(!names(&base).contains(&"powershell"));

        // Empty defaultTools: unchanged, no powershell.
        let out = apply_default_tools(tack_tools::create_coding_tools(&services), &[], &services);
        assert!(!names(&out).contains(&"powershell"));
        assert_eq!(names(&out), names(&base));

        // defaultTools replacing bash with powershell (TS windows.md recipe).
        let selection: Vec<String> = ["read", "powershell", "edit", "write"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let out = apply_default_tools(
            tack_tools::create_coding_tools(&services),
            &selection,
            &services,
        );
        let selected = names(&out);
        assert!(selected.contains(&"powershell"), "{selected:?}");
        assert!(!selected.contains(&"bash"), "{selected:?}");
        assert!(selected.contains(&"read") && selected.contains(&"edit"));
        // Unlisted built-ins are filtered out.
        assert!(!selected.contains(&"web_fetch"), "{selected:?}");

        // Both shells listed: both present, powershell not duplicated.
        let selection: Vec<String> = ["read", "bash", "powershell", "edit", "write"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let out = apply_default_tools(
            tack_tools::create_coding_tools(&services),
            &selection,
            &services,
        );
        let selected = names(&out);
        assert!(selected.contains(&"bash") && selected.contains(&"powershell"));
        assert_eq!(
            selected.iter().filter(|n| **n == "powershell").count(),
            1,
            "{selected:?}"
        );
    }

    #[test]
    fn session_arg_resolves_partial_id() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        let session = SessionManager::create(cwd.path(), Some(dir.path().to_path_buf())).unwrap();
        let id = session.session_id().to_string();
        drop(session);
        let found = tack_session::resolve_session_arg(&id[..8], dir.path());
        assert!(found.is_some());
        assert!(tack_session::resolve_session_arg("nonexistent", dir.path()).is_none());
    }

    #[test]
    fn session_id_created_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        let flags = CliFlags {
            session_id: Some("my-exact-id".to_string()),
            ..Default::default()
        };
        let session = open_session_for_flags(
            cwd.path(),
            Some(dir.path().to_path_buf()),
            false,
            &flags,
            tack_session::SessionBackend::Jsonl,
        )
        .unwrap();
        assert_eq!(session.session_id(), "my-exact-id");
    }

    /// Regression for pi #9440: an exact --session-id match is found by
    /// scanning session headers, so a session file renamed after creation
    /// (filename no longer encodes the id) still reopens instead of a new
    /// session being created.
    #[test]
    fn session_id_reopens_renamed_session_file() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        let session = SessionManager::create(cwd.path(), Some(dir.path().to_path_buf())).unwrap();
        let id = session.session_id().to_string();
        let original = session.session_file().unwrap().to_path_buf();
        drop(session);
        let renamed = dir.path().join("imported-session.jsonl");
        std::fs::rename(&original, &renamed).unwrap();

        let flags = CliFlags {
            session_id: Some(id.clone()),
            ..Default::default()
        };
        let reopened = open_session_for_flags(
            cwd.path(),
            Some(dir.path().to_path_buf()),
            false,
            &flags,
            tack_session::SessionBackend::Jsonl,
        )
        .unwrap();
        assert_eq!(reopened.session_id(), id);
        assert_eq!(reopened.session_file().unwrap(), renamed.as_path());
    }

    #[test]
    fn no_session_is_in_memory() {
        let cwd = tempfile::tempdir().unwrap();
        let flags = CliFlags {
            no_session: true,
            ..Default::default()
        };
        let session = open_session_for_flags(
            cwd.path(),
            None,
            false,
            &flags,
            tack_session::SessionBackend::Jsonl,
        )
        .unwrap();
        assert!(session.session_file().is_none());
    }

    /// Minimal AgentTool stub with a configurable deferred marker.
    struct StubTool {
        name: &'static str,
        deferred: bool,
    }

    #[async_trait::async_trait]
    impl AgentTool for StubTool {
        fn name(&self) -> &'static str {
            self.name
        }
        fn label(&self) -> &str {
            self.name
        }
        fn description(&self) -> &str {
            "stub"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({ "type": "object" })
        }
        fn starts_deferred(&self) -> bool {
            self.deferred
        }
        async fn execute(
            &self,
            _tool_call_id: &str,
            _params: serde_json::Value,
            _cancel: tokio_util::sync::CancellationToken,
            _on_update: &(dyn Fn(tack_agent_core::AgentToolResult) + Send + Sync),
        ) -> Result<tack_agent_core::AgentToolResult, String> {
            unimplemented!("stub")
        }
    }

    fn stub(name: &'static str, deferred: bool) -> Arc<dyn AgentTool> {
        Arc::new(StubTool { name, deferred })
    }

    #[test]
    fn deferred_missing_tool_error_covers_static_and_live_dynamic_pools_only() {
        let static_pool = vec![stub("mcp__docs__search", true)];
        let dynamic_pool = Some(Arc::new(std::sync::Mutex::new(Vec::new())));
        let hook = deferred_tool_missing_error(&static_pool, &dynamic_pool)
            .expect("a pool installs the missing-tool hook");
        let args = serde_json::json!({"query": "guide"});
        let call = |name| tack_agent_core::MissingToolCallContext {
            tool_call_id: "call-1",
            tool_name: name,
            args: &args,
        };

        assert_eq!(
            hook(&call("mcp__docs__search")).as_deref(),
            Some(
                "Tool mcp__docs__search is not available as a direct tool call: \
                 call tool_search first to activate it"
            )
        );
        assert_eq!(hook(&call("unknown")), None);

        dynamic_pool
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .push(stub("mcp__late__tool", true));
        assert!(hook(&call("mcp__late__tool")).is_some_and(|error| error.contains("tool_search")));
        assert!(deferred_tool_missing_error(&[], &None).is_none());
    }

    #[test]
    fn tool_selection_supports_patterns_modifiers_and_mcp_preservation() {
        assert!(tool_list_error(&[]).is_none());
        assert!(tool_list_error(&["read".to_string(), "+bash".to_string()]).is_some());
        assert!(tool_list_error(&["+mcp__*".to_string()]).is_some());
        assert!(tool_list_error(&["+powershell".to_string(), "-bash".to_string()]).is_none());

        let flags = CliFlags {
            tools: vec!["read".to_string()],
            ..Default::default()
        };
        let out = filter_tools(
            vec![stub("read", false), stub("mcp__github__search", false)],
            &flags,
        );
        assert_eq!(names(&out), ["read", "mcp__github__search"]);
        assert!(
            out.iter()
                .find(|tool| tool.name() == "mcp__github__search")
                .is_some_and(|tool| tool.starts_deferred()),
            "unnamed MCP tool is registered but search-only"
        );

        let flags = CliFlags {
            tools: vec!["mcp__github__*".to_string()],
            ..Default::default()
        };
        let out = filter_tools(
            vec![
                stub("read", false),
                stub("mcp__github__search", false),
                stub("mcp__linear__issue", false),
            ],
            &flags,
        );
        assert_eq!(names(&out), ["mcp__github__search"]);
        assert!(!out[0].starts_deferred());

        let flags = CliFlags {
            exclude_tools: vec!["mcp__*".to_string()],
            ..Default::default()
        };
        let out = filter_tools(
            vec![stub("read", false), stub("mcp__github__search", false)],
            &flags,
        );
        assert_eq!(names(&out), ["read"]);

        let flags = CliFlags {
            no_mcp: true,
            ..Default::default()
        };
        let out = filter_tools(
            vec![stub("read", false), stub("mcp__github__search", false)],
            &flags,
        );
        assert_eq!(names(&out), ["read"]);
    }

    #[test]
    fn pure_modifiers_amend_instead_of_replacing() {
        let services = tack_tools::default_services(std::env::current_dir().unwrap());
        let flags = CliFlags {
            tools: vec!["-bash".to_string(), "+powershell".to_string()],
            ..Default::default()
        };
        let filtered = filter_tools(tack_tools::create_coding_tools(&services), &flags);
        let out = apply_cli_tool_modifiers(filtered, &flags, &services);
        let selected = names(&out);
        assert!(!selected.contains(&"bash"), "{selected:?}");
        assert!(selected.contains(&"powershell"), "{selected:?}");
        assert!(selected.contains(&"read"), "{selected:?}");

        let out = apply_default_tools(
            tack_tools::create_coding_tools(&services),
            &["-bash".to_string(), "+powershell".to_string()],
            &services,
        );
        let selected = names(&out);
        assert!(!selected.contains(&"bash"), "{selected:?}");
        assert!(selected.contains(&"powershell"), "{selected:?}");
        assert!(selected.contains(&"read"), "{selected:?}");

        // A modifier can also re-add a built-in excluded by settings.
        let filtered = apply_default_tools(
            tack_tools::create_coding_tools(&services),
            &["read".to_string()],
            &services,
        );
        let flags = CliFlags {
            tools: vec!["+bash".to_string()],
            ..Default::default()
        };
        let out = apply_cli_tool_modifiers(filtered, &flags, &services);
        let selected = names(&out);
        assert!(selected.contains(&"bash"), "{selected:?}");
        assert!(selected.contains(&"read"), "{selected:?}");
    }

    /// mcp.json `exposure: "deferred"` tools pool even with the threshold
    /// off, and the pool activates tool_search.
    #[test]
    fn explicit_deferred_pools_regardless_of_threshold() {
        let tools = vec![
            stub("read", false),
            stub("mcp__github__create_issue", true),
            stub("mcp__github__search_code", true),
        ];
        let (active, pool) = split_for_tool_search(tools, 0);
        assert_eq!(
            names(&pool),
            ["mcp__github__create_issue", "mcp__github__search_code"]
        );
        let active_names = names(&active);
        assert!(active_names.contains(&"read"));
        assert!(
            active_names.contains(&"tool_search"),
            "pool activates tool_search: {active_names:?}"
        );
    }

    /// Legacy behavior: no explicit markers and the total over
    /// `mcpDeferThreshold` → every mcp__* tool defers.
    #[test]
    fn threshold_still_defers_all_mcp_when_unmarked() {
        let tools = vec![
            stub("read", false),
            stub("mcp__a__t1", false),
            stub("mcp__b__t2", false),
        ];
        let (active, pool) = split_for_tool_search(tools, 1);
        assert_eq!(names(&pool), ["mcp__a__t1", "mcp__b__t2"]);
        assert!(names(&active).contains(&"tool_search"));
        // Under/at the threshold nothing defers (0 = off).
        let tools = vec![stub("read", false), stub("mcp__a__t1", false)];
        let (active, pool) = split_for_tool_search(tools, 5);
        assert!(pool.is_empty());
        assert!(!names(&active).contains(&"tool_search"));
    }

    /// Configuring ANY exposure opts out of the blanket threshold rule:
    /// unmarked mcp tools stay direct.
    #[test]
    fn explicit_exposure_opts_out_of_threshold() {
        let tools = vec![
            stub("read", false),
            stub("mcp__big__t1", false),
            stub("mcp__big__t2", false),
            stub("mcp__sel__t3", true),
        ];
        let (active, pool) = split_for_tool_search(tools, 1);
        assert_eq!(
            names(&pool),
            ["mcp__sel__t3"],
            "only the marked tool defers"
        );
        let active_names = names(&active);
        assert!(active_names.contains(&"mcp__big__t1"));
        assert!(active_names.contains(&"mcp__big__t2"));
        assert!(active_names.contains(&"tool_search"));
    }

    /// The system-prompt section names deferred servers with tool counts
    /// (discoverability, pi's mcp_servers section).
    #[test]
    fn deferred_prompt_section_lists_servers() {
        assert!(deferred_mcp_prompt_section(&[]).is_empty());
        let pool = vec![
            stub("mcp__github__a", true),
            stub("mcp__github__b", true),
            stub("mcp__linear__c", true),
        ];
        let section = deferred_mcp_prompt_section(&pool);
        assert!(section.contains("# Deferred MCP tools"), "{section}");
        assert!(section.contains("tool_search"), "{section}");
        assert!(section.contains("- github (2 tools)"), "{section}");
        assert!(section.contains("- linear (1 tools)"), "{section}");
    }
}
