# Changelog

All notable changes to Tack are documented here. The format follows
`## [x.y.z]` version headers so `/changelog` and the startup "what's new"
notice can parse entries (same convention as TS pi).

## [1.0.26] - 2026-12-28

### Added

- **pi-ai 1.12 model catalog**: 1,762 chat models across 42 providers
  (was 1,662 across 41), including Claude Opus/Sonnet 5.6 and GPT-6.3 Astra.
  The deterministic `scripts/refresh-catalog.py` converter skips classifier,
  image, and unsupported-protocol entries explicitly. Model metadata now
  supports `label` and `rank` in `models.json`, runtime providers, catalog
  refresh, `/model`, and `tack models`.
- **Actionable deferred-tool errors and current-model identity**: directly
  calling a known deferred tool explains that `tool_search` must activate it
  first. Every request also carries a late `<model>` section with the active
  model's name/id/provider, updated on model switches and fallback without
  changing the stable prompt prefix.
- **External usage accounting**: tack-RPC 3.3 adds `session/appendUsage` to
  the Rust, TypeScript, and Python SDKs. Extensions and built-in foreground/
  background subagents can record model usage outside LLM context; v3 `usage`
  entries, the v4 usage ledger, footer, `/session`, HTML export, and `tack
  stats` all include it without double counting. Built-in subagents attach
  message-level `childSession` attribution so their independent session files
  do not get charged a second time in cross-session stats.
- **Markdown file links and MCP config schema**: existing relative/absolute
  file paths open as OSC 8 `file://` links, with line/column suffix handling
  and `markdown.showLinkUrls` (also editable in `/settings`). `tack mcp
  schema` prints the embedded `mcp.json` JSON Schema, including stdio, HTTP,
  legacy SSE, and project override-only entries.
- **llama.cpp template thinking levels**: `chat_template_caps` effort levels
  drive `/thinking` and `chat_template_kwargs`, preserving discovered levels
  for sleeping/unloaded models.
- **Faster long-prompt and streaming rendering**: Editor reuses unchanged
  layouts and materializes only visible rows; streaming frames are paced by
  recent render cost while interactive frames stay responsive.

### Changed

- **Read image results name their source**: each image result now includes
  the file path and, when a compatibility spelling was used, the actual
  spelling found.
- **Protocol version**: tack-RPC is now 3.3.0 (3.x peers with an older minor
  remain compatible).

### Fixed

- **File tools preserve real paths**: a leading `@` and Unicode spaces are no
  longer stripped or normalized. Reads try the exact path first, then macOS
  NFD/screenshot/curly-apostrophe/plain-space variants; writes always use the
  path as supplied. `file://` URLs are decoded safely, including per-segment
  percent-encoded compatibility variants.
- **Provider streaming and retry correctness**: preserve signature-only and
  differently indexed `reasoning_details`, accept URL-safe Gemini thought
  signatures, handle OpenRouter `native_finish_reason`, keep Codex WebSocket
  continuation when `max_output_tokens` changes, and add the latest Google,
  gateway, Bedrock, and OpenCode Go retry/overflow classifications. Groq
  models now explicitly disable strict tool schemas.
- **Claude strict tool fallback**: `strict: "prefer"` downgrades after
  schema/strict-limit rejections and `schema_enforcement_failed`, with a
  bounded per-session memory; `strict: "require"` still fails.
- **Gemini compat metadata**: `thinkingConfig` and `requiresToolCallId`
  override model-ID inference for custom and rolling-alias models.
- **Editor layout correctness**: resize no longer reuses another width's
  wrapping, and cursor-specific wrap counts cannot drop text or following
  lines.

### Security

- **Radius credentials are bound to their issuing gateway**: changing
  `RADIUS_GATEWAY_URL` no longer forwards the previous gateway's access or
  refresh token to the new one; sign-in is required instead. Legacy
  credentials gain the binding on their next successful refresh.

- **Dependency security**: `wasmtime`/`wasmtime-wasi`/`wiggle` are upgraded
  to 50.0.5, covering RUSTSEC-2026-0691, RUSTSEC-2026-0692, and
  RUSTSEC-2026-0693.

## [1.0.25] - 2026-12-27

### Changed

- **Automatic compaction defaults to 90% context occupancy**: when
  `compaction.reserveTokens` is omitted at both the ordinary and active-model
  override levels, Tack now reserves 10% of the model's context window instead
  of a fixed 16,384 tokens. Explicit numeric reserves (including `0`) keep
  their exact fixed-token behavior; set `reserveTokens: 16384` to restore the
  previous threshold. `/context` shows the resolved reserve and trigger.
- **`subagents.maxConcurrent` defaults to 4**: parallel and background
  subagents now share a default cap of 4 concurrent child loops instead of
  being unbounded, limiting cargo/rustc/test-binary process fan-out on
  developer machines. Set `subagents.maxConcurrent: 0` to restore unlimited
  concurrency.

### Fixed

- **Subagents no longer spawn a private `rust-analyzer` per subagent or
  bypass sandbox/LSP settings**: previously every subagent built default
  `ToolServices` with its own `LspManager` (`edit_feedback: true`,
  `disabled: false`) and no `sandbox`, so every `.rs` edit/write spawned a
  full language server per subagent even with `features.lsp: false` or
  `lspEditFeedback: false`, and subagent bash ran unsandboxed. Now
  same-checkout subagents share the session's `LspManager` (one warm server,
  session `lspEditFeedback`/`lspServers`/`features.lsp` respected) and
  worktree subagents get a worktree-rooted manager with automatic post-edit
  feedback disabled (explicit `lsp` calls still work on demand). Concurrent
  first-time `LspManager::client_for` calls for the same extension are also
  serialized so parallel subagents cannot race and spawn duplicate servers
  before the first one is cached. Subagent bash now inherits the session OS
  sandbox policy with its primary writable root rebased to the child's
  checkout (keeping `additionalDirs`).
- **ACP `ask_user` asks form-capable editors instead of failing as headless**:
  `tack acp` advertised `ask_user` but never installed an `AskUserHandler`, so
  every call returned "ask_user is unavailable in this mode" (most visible
  with `codebuddy` models, which frequently ask structured questions).
  Clients advertising `clientCapabilities.elicitation.form` (Zed, current
  JetBrains AI Chat) now receive the questions as one native ACP
  `elicitation/create` form and their answers return to the agent; declining
  or cancelling behaves like TUI Esc. Clients without form elicitation keep
  the in-band fallback.

## [1.0.24] - 2026-12-14

### Fixed

- **ACP: JetBrains Air no longer times out on "Choose AI Provider"**: `tack acp`
  now advertises one agent-managed auth method ("Use tack's own configuration")
  and pushes the JetBrains `_auth/status_update` extension (`kind: external`)
  plus the `authStatus` capability marker. Air can leave its sign-in loading
  state and keep using tack's own provider credentials; no JetBrains AI login
  is involved.

### Security

- **Dependency advisories cleared**: `cargo deny check` passes again after new
  RustSec advisories landed against the previous lockfile. This release updates
  `serde_json` to 1.0.157, `wasmtime`/`wiggle` to 50.0.4, and `jsonwebtoken`
  to 12 with `ed25519-dalek` 3 (`curve25519-dalek` 5.1), covering
  RUSTSEC-2026-0620, -0633…-0648, -0649/-0650, and -0659.

## [1.0.23] - 2026-11-29

### Added

- **Upstream v1.7.0 model catalog**: the embedded catalog was regenerated from
  the `@earendil-works/pi-ai` 1.7.0 data (1662 models across 41 providers).
  It adds GPT-6.2 Astra/Sol, Claude Opus 5.5 / Fable 5.2, Gemini 4, GLM 5.3,
  MiniMax-M3, Kimi K2.7/K3.1, DeepSeek v4.1, the current Qwen Token Plan
  gateways, and the new `meta` provider (`META_API_KEY`), and drops models
  their providers shut down (gpt-5-chat-latest, Groq's llama models,
  devstral/pixtral, Together). Per-model `compat` data now also carries
  upstream's mid-conversation and strict-mode flags.
- **Provider defaults**: `default_model_for` follows upstream's
  `defaultModelPerProvider` table instead of the first catalog entry, so
  `--provider openai` selects GPT-6.2 Sol rather than whatever sorts first.
- **Thinking-level changes keep the prompt cache on OpenAI Responses and
  Codex**: models with `compat.supportsMidConvoEffort` (the GPT-6 family) now
  send level changes as `configuration_update` input items and keep the
  request-level effort stable. Each reply records `providerThinkingLevel` so a
  later request can restore it. Codex pins the request to the transcript's
  first level; the public OpenAI/Azure APIs keep `medium` and restore every
  earlier reply's level.
- **MCP stateless revision (`2026-07-28`)**: `mcp.json` entries accept
  `protocol` — `"auto"` (default) keeps the legacy `initialize` handshake and
  retries with `server/discover` only when the server rejects `initialize`;
  `"2026-07-28"` speaks only the stateless revision; `"initialize"` keeps the
  legacy handshake. Legacy SSE entries always use `initialize`.
- `compat.promptCacheKeyMode` (`"auto"`/`"enabled"`/`"disabled"`) for
  `openai-completions` and `openai-responses`: omit `prompt_cache_key` for
  endpoints that reject it, or send it to compatible proxies.
- Google `compat.supportsStrictMode` plus strict Gemini tool sampling: Gemini
  3+ (including prefixed ids such as `vendor-gemini-4-argon`) sends strict
  schemas and `functionCallingConfig.mode = "VALIDATED"`, and the compat switch
  covers models served under ids without a version.
- **Provider response events carry HTTP status**: extension
  `after_provider_response` now fires once per HTTP attempt (errors and
  retries included) with the response `status` and `headers`, so handlers can
  read `retry-after` and rate-limit information.

### Fixed

- **ACP session replay carries tool output**: `session/load` re-sent tool
  calls as completed-but-empty cards, so clients that resume a session from
  the agent (Zed, JetBrains AI Chat) showed every bash/read/write result as a
  blank card that could not even be expanded. Replay now attaches each
  result's output — fenced like live output, and capped at 8 KiB (head+tail)
  per result so one resume does not ship a whole session's shell history.
- **MCP stateless fallback matches the reworked upstream revision**: `auto`
  now retries `server/discover` for any rejected `initialize` — any JSON-RPC
  error or a 4xx answer (401/403, 5xx, timeouts and socket failures are not
  retried) — bounded to 10 seconds, and a failed retry reports both causes. A
  Streamable-HTTP fixture covers JSON-RPC-error, plain-text-4xx and plain-500
  answers and asserts the request order.
- **Follow-up confirms autocomplete**: the follow-up key now applies the
  selected completion first. A command name is queued with it; a path/plugin
  completion is only inserted, and the next press queues it (upstream
  `27157503e`).
- **Kitty images survive a full redraw**: a destructive clear (`2J`/`3J`, for
  example a window resize) drops the upload cache so the next frame re-sends
  the pixel data instead of a placement whose image the terminal already
  discarded.
- **GNU screen keeps its colors**: screen does not forward 24-bit color
  unless its `truecolor` option is on, which an inherited `COLORTERM` cannot
  tell, so `TERM` values starting with `screen` now use 256 colors (except the
  `screen-*-direct` build).
- **Prompt templates keep apostrophes and unclosed quotes intact**:
  `doesn't` no longer opens a quote that swallows the rest of the line, `\"`
  and `\'` inside the matching quote produce the quote character, and an
  unclosed quote is kept as literal text (upstream #11861).
- **Bash output never claims a missing file**: when the full-output temp file
  cannot be written (full `/tmp`, quota, no permission) the truncated output
  is kept and the footer says why, instead of printing `Full output: ` with an
  empty path. Task snapshots also gain `fullOutputError`.
- **Overflow detection ignores longer identifiers**: `request_too_large` must
  be a complete ASCII identifier, so an unrelated `plugin_request_too_large`
  error no longer triggers compact-and-retry (upstream #12438).
- **GitHub Copilot tool calls**: Copilot's Responses models send an explicit
  `strict` field (an omitted one is read as strict, which made the model
  invent optional arguments), its Claude models opt into strict tools, and
  Copilot's `reasoning_opaque` is stored on the thinking block and replayed
  next to `reasoning_text` (upstream #12286/#12332/#12505).
- **Wayland clipboard**: `wl-copy` is invoked with an explicit
  `--type text/plain`, so clipboard managers that drop MIME-sniffed guesses
  (for example Klipper reading `application/x-ruby`) keep the copy.
- **Retries**: Cloudflare HTTP 525 and "request rate increased too quickly"
  throttling are classified as transient.
- **ACP tool output no longer distorted by Markdown clients**: tool results are
  sent as a fenced code block. JetBrains AI Chat renders ACP text
  content as Markdown, so raw shell/file output was reparsed — a `---`
  separator promoted the preceding lines to a setext heading (the oversized
  bold text in the chat), `docs/*.md` opened runaway italics, and indented
  lines became nested code blocks. The fence is longer than any backtick run
  in the payload, so outputs containing code fences round-trip.

## [1.0.22] - 2026-11-27

### Added

- **Plugin session entries and lifecycle wire traces**: tack-RPC 3.2 adds
  `session/appendEntry` to the Rust, TypeScript, and Python SDKs. JSON print
  writes the session header first and streams entries appended by startup
  handlers as `entry_appended` before `agent_start`; RPC startup and
  new/switch/fork/clone replacement handlers emit each persisted entry event
  exactly once and before the command's success response. TUI, print, and RPC
  share the append API without holding session state locks across plugin
  callbacks. Session lifecycle completion requests await handler side effects,
  with a v3.1 notification fallback for older plugins.

- **RPC prompt dispositions and replacement lifecycle**: successful `prompt`
  responses now report `started`, `queued`, or `handled`; `steer` and
  `follow_up` report their queue outcome. Extension commands and blocked
  `UserPromptSubmit` inputs are handled without a synthetic run, while a
  started response is flushed before `agent_start`. `new_session`,
  `switch_session`, `fork`, and `clone` drain the previous run and emit one
  `sessionShutdown` / `sessionStart` pair with the replacement reason before
  their success response.

- **Per-model compaction budgets and validation**: `compaction.modelOverrides`
  accepts exact `provider/modelId` entries with independent `reserveTokens`
  and `keepRecentTokens` overrides. Manual, automatic, overflow, and `/context`
  paths resolve the active model; ordinary settings remain the fallback.
  Ordinary and active override values are lazily validated as non-negative
  safe integers, and malformed active entries produce errors rather than a
  silent fallback on TUI, print, RPC, ACP, and remote surfaces.

- **Durable recovery omissions with source-entry finalization**: session-backed
  hooks persist messages before publishing `message_end`, retaining source
  entry ids for recovery. Overflow and recoverable-length retries omit the
  failed assistant and matching tool results from model-visible context before
  compaction, without deleting raw history. Truncated tool calls instead fail
  into results and continue naturally without an omission. Actionable
  turn-boundary drafts remain a separate follow-up.

- **Skill autocomplete ranking**: slash completion now uses upstream fuzzy
  scoring. Skill bare-name matches rank before full-name-only matches, so
  `/idea` prefers `research-idea`, while `/skill` and shorthand such as
  `/skbra` retain the expected completions.

- **Provider session routing and llama.cpp thinking discovery**: OpenRouter,
  Baseten, Fireworks, and Cloudflare affinity flags now emit their protocol-
  appropriate session headers (disabled by `cacheRetention: "none"`), while
  OpenCode/OpenCode Go always send `x-opencode-session` when a session id is
  available. Loaded llama.cpp models are probed with
  `/props?model=<id>&autoload=false`; `enable_thinking` chat templates enable
  the Qwen reasoning map without probing sleeping or unloaded models.

- **Imported context edits now drive model-visible history**: v3
  `context_edit` entries omit or replace earlier user/assistant/tool-result/
  custom messages on the active branch without changing raw history. The same
  projection feeds prompts, compaction, branch summaries, and token estimates;
  v4 migration preserves target ids and post-compaction retained-tail edits.
  `SessionManager::append_context_edit` now provides the explicit write API;
  actionable turn-boundary drafts remain unwired.

- **Two-stage plugin context transforms**: tack-RPC 3.1 adds the optional
  `transformContextWithSystem` capability. Ordinary `transformContext`
  handlers edit the non-system projection first; full-system handlers then
  receive the complete transcript and authoritatively control final prompt
  and tool replay, including deletion without fallback resurrection. The
  capability and dispatch are implemented in the Rust, TypeScript, and Python
  SDKs.

- **Project MCP overlays and provider-backed HTTP auth**: trusted project
  entries may now override just `enabled`, `exposure`, or `toolExposure` on a
  global server, inheriting transport and credentials; invalid or unsafe
  replacements leave the global definition intact. Global and extension
  Streamable HTTP servers can use `auth.provider` to re-resolve a provider
  credential on every POST/streaming GET/DELETE, including OAuth refresh and
  derived API keys, without entering MCP OAuth or persisting tokens in
  `mcp-tokens.json`. `tack mcp list` uses the same merge/auth path, and
  login/logout points to the owning provider.

- **Deferred MCP servers no longer block the first prompt**: all enabled
  servers connect in the background, but only direct servers participate in
  the bounded 10-second startup wait. `tool_search` waits for deferred servers
  on demand and merges their tools into the live pool in TUI, print, RPC, and
  ACP. `--tools`/`--exclude-tools` accept `*` patterns, pure `+name`/`-name`
  modifiers work for CLI and layered `defaultTools`, non-MCP allowlists retain
  unnamed MCP tools as search-only, and `--no-mcp` disables configured MCP
  servers for the run.

- **Current Azure, Kimi, Qwen, Gemini, and Copilot provider support**: Azure
  Foundry Chat Completions supports normalized endpoints and deployment-name
  mapping; Qwen Token Plan adds Individual CN and per-plan credential fallback;
  Gemini 4+/prefixed ids use `thinkingLevel`; Copilot reads top-level reasoning
  usage. The embedded catalog now contains 1179 models.

### Changed

- **Azure and Kimi Coding provider configuration migrated**: use provider id
  `azure` in `auth.json`/`models.json` (the Responses API id remains
  `azure-openai-responses`; the legacy provider id and its stored credentials
  remain compatible aliases).
  Kimi Coding now uses OpenAI Completions at
  `https://api.kimi.com/coding/v1`; custom `baseUrl` overrides must include
  `/v1`. Qwen Team/Individual gateways moved to the current QwenCloud/Qianwen
  hosts, with plan-specific API keys taking priority over shared regional keys.

### Fixed

- **Dependency security updates**: `rustix` 1.1.6 addresses zero-length
  extended-attribute buffer initialization, and `url` 2.5.9 removes recursive
  `blob:` origin stack exhaustion (also relevant to MCP redirect handling).

- **Google thinking levels honor each model's supported map**: Google
  Generative AI and Vertex clamp requested and disabled reasoning upward
  before falling back downward, preserve native `medium`, accept case-
  insensitive mapping values, and no longer emit a hard-coded unsupported
  `MINIMAL`/`HIGH` level. Invalid mappings become request errors.

- **Plugin session lifecycle uses the protocol's actual event names**:
  `sessionStart` and `sessionShutdown` replace the previous snake_case and
  non-standard `session_end` emissions, which default subscribers could not
  receive. Startup/resume/replacement/quit reasons are included.

- **Queued tool calls no longer look stuck while a long sibling call runs**:
  tool cards registered from the streaming assistant message now show a
  queued state (○ "not started yet") and only flip to running when
  execution actually starts, instead of appearing to execute for the whole
  wait. Sequential batches (e.g. those containing `bash`) no longer force a
  foreground subagent's sibling calls to wait for it: the subagent runs
  concurrently while the other calls keep their sequential semantics, so
  quick `bash`/`read` results print immediately instead of after the
  subagent finishes.

- **`/session` during an active run reports the real session**: the command
  previously read the in-memory placeholder that parks the live session
  while a run is active, showing a fresh session id, `(in-memory)` as the
  file, and zero tokens/cost. It now reads the parked session and keeps
  reporting the restored session after the run hands it back.

- **Large streamed tool arguments no longer reparse every accumulated prefix**:
  a shared incremental JSON parser feeds every delta once for Anthropic,
  Bedrock, Mistral, OpenAI Completions/Responses, tack-messages, and CodeBuddy,
  with bounded snapshot copying and forced EOF/error catch-up. Raw arguments
  are still validated by the strict final parser before execution; Responses
  authoritative replacement, grammar/custom plain-text input, concurrent tool
  calls, and existing session/wire formats retain their previous semantics.

- **OAuth refreshes preserve rotating credentials across processes and
  cancellation**: provider and MCP refreshes serialize the complete
  reload/request/persist cycle with mandatory cross-process locks, while
  store-wide locks protect unrelated entries. Once started, refreshes are
  detached from caller cancellation and awaited during graceful exit; commit
  checks prevent late responses from overwriting a newer sign-in or restoring
  a logged-out credential.

- **MCP OAuth storage and authorization are isolated and hardened**: token
  entries are keyed by server name + normalized URL, with atomic migration of
  legacy name-only entries. `oauth.authServerMetadataUrl` replaces broken
  discovery metadata, RFC 9207 `iss` binds authorization responses to the
  expected server, step-up retains granted scopes, and authorization URLs are
  restricted to HTTP(S). Interactive sign-in is cancellable, rejected tokens
  refresh before browser fallback, and `tack mcp login --timeout <seconds>`
  bounds the whole flow (default 300).

- **Console close and termination signals run bounded cleanup**: SIGHUP and
  SIGTERM on Unix and `CTRL_CLOSE_EVENT` on Windows now enter the existing
  TUI/print/RPC cancellation, session, extension, and OAuth-persistence
  cleanup, with a four-second forced-exit backstop. RPC bash and prompt work
  are cancelled and drained before lifecycle teardown, preventing descendant
  processes and late session writes from escaping shutdown.

- **Upstream delta reports parse bilingual baselines and separate new
  architecture work**: `scripts/upstream-delta.sh` accepts both the canonical
  English `Aligned-to commit` row and the Chinese `对齐到的 commit` row. Reports
  now have dedicated `tui`, `mcp`, `codemode`, `chord`, `durable`, `apps/p2`,
  `apps/p2-mac`, and `apps/p3` groups, plus a non-overlapping stable-mainline
  versus experimental-architecture view. Offline tests cover both languages,
  real per-directory commits, and cross-directory classification.

- **Malformed final tool arguments can no longer execute a salvaged prefix**:
  streaming previews remain tolerant, but completed Anthropic, Bedrock,
  Mistral, OpenAI Completions, and OpenAI Responses calls require a JSON object
  after strict parsing and safe string repair. Failures preserve the cause and
  raw text in the additive optional `toolCall.argumentsError` session field;
  the agent returns an error ToolResult without running the tool in either
  sequential or parallel mode. Responses streams that complete without a
  tool call's `output_item.done` now fail instead of exposing a runnable
  partial call.

- **Strict-schema fallback and Anthropic schema replay handle real MCP tools**:
  untyped schema nodes disable strict conversion in `prefer` mode and produce
  the declared error in `require` mode, while enum-only nodes remain valid.
  Non-strict Anthropic tool schemas retain root `additionalProperties`,
  `$defs`, and `definitions`, including local `$ref` targets, without widening
  the strict-schema subset.

- **Output limits leave context headroom and overflow detection covers more
  gateways**: provider requests clamp the explicit or model-default output
  limit against usage-anchored context estimates, reserving the greater of
  4096 tokens or 15% of estimated input, with a bounded 32768-output fallback
  near the window limit. This accommodates OpenRouter input overcounts.
  LiteLLM pre-call errors, Z.AI CN wording, and genuine HTTP 413 status
  prefixes are recognized as context/request overflow without matching `4130`
  or a status mentioned only in a response body.

- **Retry policy distinguishes transient failures from permanent limits at
  both request layers**: initial HTTP failures and in-band assistant errors
  now share one classifier. It covers temporary provider/gateway failures,
  exact Anthropic `api_error` events, incomplete responses, and standalone
  Node socket codes, while quota, billing, subscription-sharing, and Z.AI
  1308 limits remain non-retryable. Numeric HTTP statuses and socket codes
  require token boundaries so request IDs and lookalike identifiers do not
  trigger retries.

- **Bash output keeps an over-long line followed by blank lines**: tail
  truncation now retains the useful end of that line instead of returning only
  whitespace or `(no output)`, preserves the blank-line suffix, and names the
  partial line correctly in the truncation footer. LF and CRLF inputs are
  covered by regression tests (upstream #12350).

- **Print mode reports output-token truncation**: a response ending with
  `stopReason=length` still writes its partial text to stdout, now also emits
  a warning on stderr, and exits 1 so one-shot scripts do not mistake an
  incomplete answer for success (upstream #10799).

- **Fullscreen editing keys reach their intended focus**: bare Home/End now
  move within the editor while Ctrl+Home/Ctrl+End jump to transcript
  boundaries. With autocomplete open, PageUp/PageDown move through completion
  candidates instead of scrolling the transcript (upstream #10314 and the
  autocomplete portion of #7629).

- **OpenAI-compatible request compatibility is less surprising**: non-OpenAI
  hosts now default instruction messages to `system` instead of `developer`;
  requests with tools disabled omit `tools: []` even when history contains
  tool calls; and two model `compat` overrides,
  `requiresNonNullAssistantContent` and `requiresToolsWithToolHistory`, allow
  explicit opt-in for proxies with the opposite requirements. This addresses
  Groq/vLLM/LiteLLM-style 400 responses without removing escape hatches for
  older Anthropic proxies.

- **The `/resume` picker keeps its selection across refreshes**: renaming or
  changing sort order preserves the selected session by path instead of
  jumping to the first row. Deletion selects the next row, or the previous one
  when the deleted session was last.

- **Summary requests use the model's output limit**: compaction and abandoned
  branch summaries no longer derive fixed caps from `reserveTokens` (or a
  hard-coded branch limit). `reserveTokens` now only controls when compaction
  starts; summaries explicitly use the active model's `maxTokens`, avoiding
  reasoning exhaustion from an unrelated small budget (upstream #11036).

## [1.0.21] - 2026-11-22

### Added

- **Built-in Herdr client**: the interactive TUI now reports `working`,
  `idle`, and `blocked` lifecycle state when running in a Herdr pane, covers
  permission and other agent-input dialogs, and releases the pane on exit.
  Persistent sessions report their ID and a session- and model-aware resume
  command that preserves the agent directory and replays the transcript, so
  Herdr can reopen the current session with the same settings, credentials,
  and visible history after a restart. The integration is automatic,
  asynchronous, best-effort, and requires no plugin or Herdr-side
  installation; see `docs/herdr.md`.

- **`--agent-dir <DIR>` CLI flag**: overrides the agent directory used for
  settings, credentials, providers, and sessions, taking precedence over
  `TACK_AGENT_DIR`. Herdr uses the same flag to make restored sessions
  self-contained across platforms.

## [1.0.20] - 2026-11-20

### Fixed

- **Refreshed model catalogs now preserve canonical model IDs**: current
  `@earendil-works/pi-ai` provider data uses `chat:<id>` storage keys with
  the real model ID in the entry's `id` field. Tack no longer exposes those
  storage keys as model IDs, and discards previously corrupted catalog
  caches on startup (falling back to the embedded catalog). ACP startup
  configuration errors are also returned as normal errors instead of
  panicking and appending to `crash.log`.

- **Dependency security sweep**: Wasmtime 50.0.3 addresses the November
  2026 runtime/WASI advisories, including a Windows WASI filesystem sandbox
  escape (RUSTSEC-2026-0587). The new `chrono` unmaintained notice
  (RUSTSEC-2026-0543) reports no vulnerability and is documented as a
  non-blocking exception while a replacement migration remains follow-up
  work.

## [1.0.19] - 2026-11-10

### Fixed

- **Automatic compaction now shrinks token-dense sessions and remains
  recoverable on the next turn**: `minKeptTurns` is a soft preference when
  honoring it would retain more tokens than are summarized (previously two
  large turns could leave nearly the whole window intact). Subsequent
  compactions also include the previous checkpoint's materialized retained
  tail in the summary input; this both preserves that history and allows
  overflow recovery when the first tool turn after a compaction overflows.

- **Dependency security sweep**: `rmcp` 3.9.0 fixes OAuth client SSRF and
  two Streamable HTTP denial-of-service issues; `rusqlite` 0.41.1 upgrades
  the bundled SQLite through `libsqlite3-sys` 0.39.1 (RUSTSEC-2026-0457,
  RUSTSEC-2026-0459, RUSTSEC-2026-0461 and RUSTSEC-2026-0462).

## [1.0.18] - 2026-11-06

### Fixed

- **`web_search` no longer presents a degraded keyless scrape as an answer**:
  from some egresses (notably mainland China, where `www.bing.com` redirects to
  `cn.bing.com`) the scraped SERP answers only the first query term — “best
  cloud hosting” returned ten dictionary pages for “best” — while still looking
  like a normal result list. A result set that mentions fewer than 60% of the
  query's terms now counts as degraded: the scrape chain moves on to the other
  keyless backend (previously any non-empty set ended the chain), and if both
  are degraded the best attempt is still returned but prefixed with a warning
  pointing at `webSearch.provider` instead of being passed off as an answer.
  Bing results are also URL-cleaned (`&amp;` in `href` is decoded, `bing.com/ck/a`
  click-tracker wrappers are unwrapped to the real target) and ad blocks that
  some markets render inside a `b_algo` shell are dropped. Each keyless scrape
  attempt is capped at 10s (the pair used to cost a fixed 30s per attempt when
  the fallback is blackholed), so a degraded search costs ~13s instead of ~31s.

## [1.0.17] - 2026-11-05

### Fixed

- **Dependency security sweep**: `zip` 9.3.0 (extraction symlink/SUID/DoS
  advisories), `rustls` 0.23.46, `tokio` 1.54.1, `rustls-webpki` 0.103.16,
  `webpki-roots` 1.0.11, `pulldown-cmark` 0.13.6 and `ctutils` 0.4.8.
  `crypto-bigint` 0.5 remains only through jsonwebtoken's unused p256/p384
  support (tack signs RS256 only); documented as a `deny.toml` exception.

## [1.0.16] - 2026-11-05

### Fixed

- **`ctrl+s` now sends a queued message when the editor is empty**: the queued
  echo has always advertised "ctrl+s send now", but with an empty editor the
  shortcut was a no-op — the message had to be recalled first. It now
  withdraws the newest queued message and resubmits it immediately (aborting
  the current run, or starting one when idle). Messages the agent already
  drained are left alone (no double send), and the draft flow is unchanged.

## [1.0.15] - 2026-11-05

### Fixed

- **Queued-message recall can no longer grab a message that is already being
  sent**: `alt+↑` used to remove the transcript echo and withdraw the text in
  the short window between the agent loop draining a queued steering message
  and the UI marking it delivered. The message was already on its way (so it
  could be submitted twice), and the "out of sync" fallback could even evict
  a different still-queued message. Recall now checks the queue first: if the
  text is gone the echo stays and a notice explains that it is already on its
  way. Recalling also clears an autocomplete popup computed for the old
  editor draft.
- **`alt+↑` now works on macOS terminals that send Option as Meta**: Terminal.app
  (with "Use Option as Meta key") and iTerm2 in Meta mode encode Option+↑ as
  `ESC ESC [ A`. crossterm 0.29 splits that into Esc, `[`, `A`, so pressing the
  recall key aborted the running turn and typed `[A` instead. The terminal
  input layer folds the double-escape CSI/SS3 shape back into Alt+↑ (and the
  other arrows/Home/End), leaving ordinary Escape and typing untouched.

## [1.0.14] - 2026-10-31

### Fixed

- **`/worktree apply` is retryable**: it now refuses a repository with
  uncommitted tracked changes *before* touching anything, and a failed or
  conflicting squash merge is rolled back to the pre-merge state (a
  conflicted `merge --squash` writes no `MERGE_HEAD`, so `git merge --abort`
  could not undo it). Previously the first failure left the worktree clean,
  every retry then reported "no changes", and the child's committed work
  never landed — after which `discard` deleted its only copy.
- **Worktree registry writes are serialized**: a process-wide lock plus a
  sibling `<agentDir>/worktrees.guard` for other tack processes. Eight
  parallel subagents used to lose seven of their rows, which also disabled
  the "refuse apply/discard while the owning subagent is still running"
  guard for the lost records.
- **`/tasks` folds tabs as well as CR/newlines** in row labels, status lines
  and the steering compose box, so a command or compiler error containing a
  tab cannot desync the panel layout.

## [1.0.13] - 2026-10-31

### Added

- **`/tasks` control panel**: background bash tasks and fire-and-forget
  subagents share one live registry in the TUI. Rows update in place
  (stable registration order), Enter opens a tail-following output viewer
  with scrolling, `x` cancels the selected running task (process tree for
  bash, cancellation token for subagents), and `c` clears finished rows.
  `m` on a running subagent opens an inline message box — the text is
  queued and steered into the child loop at its next turn boundary (bash
  tasks have no message channel). Headless surfaces keep using
  `bash_output`/`bash_wait`.
- **`/worktree` management**: every subagent worktree is recorded in
  `<agentDir>/worktrees.json` (task label, branch, path). `/worktree [list]`
  shows branch, label, diff summary and path; `/worktree apply [branch]`
  commits the worktree's changes on its branch and squash-merges them into
  the current repo's index (staged, not committed); `/worktree discard
  <branch>` removes the checkout and branch (only `tack-subagent-*`
  branches; never the active checkout); `/worktree prune` forgets rows whose
  worktree disappeared. Apply/discard are refused while an agent run is
  active, and while the worktree's own background subagent is still
  running in this process (stop it from /tasks first).
- **Shared task board**: subagents started from the TUI now receive the
  parent session's `todo` tool backed by the same state, so a parent can
  seed a plan and parallel children claim/complete items on one board
  (custom agent `tools:` whitelists still apply).

### Fixed

- **macOS SIGABRT when WASM plugins coexist with child processes**:
  upgraded wasmtime 49.0.2 → 50.0.1. In 49.x the macOS Mach exception
  handler thread called `mach_msg` with `MACH_RCV_INTERRUPT` and aborted
  the whole process on `MACH_RCV_INTERRUPTED`, so any caught signal
  (e.g. `SIGCHLD` from a spawned child) delivered to that thread could
  crash the process — the flaky `cargo test -p tack-app --lib` abort, and
  a real crash for any long-lived process that embeds WASM extensions and
  spawns subprocesses. wasmtime 50 drops the flag and retries the receive
  (upstream issue #14393, PR #14414). Because 50 also makes
  `Store::call_hook` read-only, fuel/epoch re-arming on protocol progress
  now lives in wrappers around WASI `fd_read`/`fd_write`; the limits
  behave exactly as before.

## [1.0.12] - 2026-10-29

### Removed

- **Dedicated `git` tool**: git operations now go through `bash`, so normal
  shell pipelines, `&&`, quoting, and redirection work without a second
  command parser. The existing sandbox and `Bash(...)` permission rules apply;
  use rules such as `Bash(git push *)` instead of the removed `Git(...)`
  rules. Git-specific read-only auto-approval has also been removed.

## [1.0.11] - 2026-10-18

### Added

- **Anchor-range and replace-all edit modes**: `edit` now accepts
  `{from, to?, newText, mode?, expectLines?}` to replace a contiguous region
  between two anchors (`to` omitted = through EOF; `mode: "inclusive"`
  also removes the `to` anchor's line; `expectLines` guards the range
  size), and `{oldText, newText, all: true, count?}` to replace every
  exact occurrence (fuzzy matching is disabled for replace-all, and
  `count` makes an unexpected occurrence count reject the call). Anchors
  are exact-only and must each be unique: a duplicated `from`/`to` rejects
  the whole call and lists every match location — it is never guessed and
  never all replaced. Large contiguous deletions no longer require
  quoting the entire block as `oldText`.

- **Self-auditable edit results**: successful edits return a compact diff
  of the affected regions (capped; the full diff stays in the tool
  details), a multi-hunk call now reports **every** failing edit in one
  rejection instead of only the first, and a closest match that differs
  only in whitespace/indentation is called out explicitly.

### Fixed

- **Inline-mode thinking blocks no longer leave blank bands or lose their
  visible tail when a run ends**: 1.0.10 anchored the viewport with
  phantom blank rows when a streamed thinking block folded into its
  "Thought for a while" label above the viewport top. The blanks did keep
  old scrollback rows off the screen, but they also erased the thinking
  rows that were still visible (those never reached the scrollback) and
  left a blank band between the thinking history and its label; a fold
  that did not realign still fell back to the pull-back duplication it
  was meant to stop. The main screen now keeps a thinking block that was
  already printed expanded after the run: the committed entry renders
  exactly the rows the streaming partial printed, so the frame does not
  shrink above the viewport at all — nothing is blanked, pulled back, or
  lost, and no blank band appears. Blocks that still fit on screen fold
  in place as before. Above-viewport rewrites that cannot be avoided
  (ctrl+t/compaction of printed history, `/new`, tree jumps) now reprint
  the frame on a cleared screen + scrollback instead of padding blanks:
  no duplicated rows and no blank band, at the cost of replacing the
  superseded scrollback copy.

- **Inline-mode thinking blocks no longer stay expanded for the rest of the
  session**: the run-end pin above had no expiry — ctrl+t's "collapsed"
  state could not fold those blocks, and any later reprint (terminal
  resize, `/fullscreen` switch) brought the full thinking back. The pin now
  lives only while its entry is part of the visible window: once the whole
  entry has scrolled above the viewport the block folds back to its
  "Thought for a while" label (a scrollback-only shrink the renderer
  applies without repainting, clearing, or duplicating rows), a resize or
  screen-mode reprint drops the pins (nothing is "already printed" in a
  fresh frame), and ctrl+t's collapse now wins over the pin. The commit
  frame itself is unchanged: a block whose fold would straddle the
  viewport top still stays expanded until it scrolls off.

## [1.0.10] - 2026-10-11

### Fixed

- **Inline-mode scrollback no longer shows duplicated content when a
  thinking block collapses**: when a streaming thinking block folded into
  its "Thought for a while" label (or history was compacted) with the cut
  straddling the viewport top, bottom-aligning the shorter frame pulled
  rows that had already scrolled into the terminal's append-only
  scrollback back onto the screen — scrolling up showed those rows twice
  (plus the stale expanded thinking). The main-screen renderer now
  splices a band of phantom blank rows at the collapse point so the
  visible window stays anchored (label and response keep their screen
  rows; nothing old reappears). The blanks scroll out through the
  scrollback naturally as new output appends and are garbage-collected
  from the renderer's retained frame once safely above the window — no
  full-screen clear, no scrollback wipe, no paired-reclaim repaint
  storms. Wholesale transcript replacements (/new, tree jumps) are
  detected by a realignment guard and keep the classic repaint.

- **LSP post-edit feedback no longer reports ghost errors**: the edit/write
  diagnostics summary tracked each file's last `publishDiagnostics` against
  its last content sync — errors in files edited since their last publish
  (stale by construction, e.g. flycheck output computed against a
  mid-refactor workspace) are omitted from the cross-file summary with a
  disclosure, and a summary read before the server analyzed the edit is
  marked as possibly predating it instead of claiming a clean file.

### Security

- **wasmtime 49.0.1 → 49.0.2**: fixes seven upstream Wasmtime advisories
  affecting the WASM extension sandbox (GC heap corruption via mis-typed
  tag imports / `try_call` rooting, stack buffer overflow in async-lifted
  component callbacks, `poll_oneoff` fuel bypass, host memory exhaustion
  without guest stdio, uninitialized padding leak in `fd_readdir`, host
  panic via pre-epoch filesystem timestamps) — RUSTSEC-2026-0321
  through RUSTSEC-2026-0327.

## [1.0.9] - 2026-10-05

### Added

- **MCP management CLI**: `tack mcp list` (connects every enabled server,
  prints state/tools/errors, exits 1 when an entry is invalid or an
  enabled server is not connected), `tack mcp add` / `tack mcp remove`
  (user-level by default, `--local` for the project file; edits preserve
  unrelated mcp.json content), `tack mcp login` / `tack mcp logout`
  (interactive OAuth sign-in / token-cache removal) — session-free,
  mirroring `pi mcp`.
- **MCP config: `enabled`, `timeout`, `${VAR}` interpolation**: mcp.json
  entries accept `"enabled": false` (listed as disabled, never connected),
  `"timeout": <seconds>` per tool/resource/prompt request (default 60, `0`
  disables; progress notifications reset the clock), and `${VAR}`
  environment interpolation in `env`/`headers`/`oauth.clientSecret`
  values. OAuth entries also accept `clientSecret`, `callbackPort` and
  `callbackUrl` (loopback-validated) for pre-registered clients and fixed
  redirect URIs.
- **MCP connection resilience**: a tool call that finds its connection
  closed reconnects (re-spawning stdio children / re-dialing HTTP) before
  failing, and `tools|resources|prompts/list_changed` notifications
  refresh the cached capability lists in place.
- **MCP tool annotations reach the permission system**: server-declared
  `readOnlyHint` classifies MCP tools as read-only for permission
  auto-allow (a contradictory `destructiveHint` wins), and approval-chain
  plugins receive all four hints as `mcpAnnotations` evidence.
- **MCP `exposure` / `toolExposure` (search-based tool loading, pi-style)**:
  mcp.json entries accept `"exposure": "deferred"` (tools are NOT declared
  to the model; `tool_search` loads matches on demand — the big win when a
  server offers hundreds of tools) and `"hidden"` (unreachable), plus
  per-tool `toolExposure` overrides with exact names or `*` patterns
  (exact wins, then longest/most-specific pattern). pi's `"codemode"`
  values map to `"deferred"` (tack has no codemode tool). Deferred servers
  are named in a "Deferred MCP tools" system-prompt section so the model
  knows `tool_search` reaches them; activated tools stay declared on the
  session branch via the existing transcript mechanism. Configuring any
  `exposure` opts out of the `mcpDeferThreshold` blanket rule. `tack mcp
  list` shows effective exposures.

- **Plugin surfaces over the remote protocol**: `tack serve` now exposes
  plugin slash commands, declarative widgets, autocomplete providers,
  `ui/select`/`ui/confirm`/`ui/input` dialogs and MCP elicitation to
  remote clients as an additive v1 protocol extension. New commands:
  `list_ext_commands`, `invoke_ext_command`, `list_ext_widgets`,
  `ext_widget_action`, `list_ext_autocomplete`, `ext_autocomplete`,
  `ext_dialog_response`. Server-push events (`ext_widget_update`,
  `ext_widgets_removed`, `ext_dialog_request`, `ext_dialog_closed`) are
  gated on hello capability negotiation (`ext_widgets`, `ext_dialogs`),
  so pre-extension clients see exactly the original v1 event stream.
  Plugin dialogs broadcast to every dialog-capable client (first answer
  wins) and fail fast when nobody can answer. `tack client` opts into
  both capabilities and gains `/ext`, `/widgets`, `/complete`, `/answer`
  and `/cancel` commands; plugin command invocations run off the
  connection loop so a command can itself show a dialog the same client
  answers.
- **Plugin approval chain wired on every prompt-capable surface**: ACP
  (`session/request_permission`) and remote-host sessions now consult
  reviewer plugins (`capabilities.hooks.approvalReview`) at the
  would-prompt point, joining the TUI and rpc surfaces. `tack serve`
  loads the extension host for the first time: plugin hook bridges run
  before the permission layer in remote sessions (a guardrail plugin can
  no longer be bypassed by driving a remote session), plugin tools are
  available, and provider lifecycle events fire.
- **MCP sampling for plugin (Level-2) connections**: MCP servers that
  ARE plugins can now request LLM completions (`sampling/createMessage`)
  when `mcpSampling` is on. The session model is resolved per request
  through a shared cell published as sessions start and models change,
  so every connection — config-file or plugin — samples against the
  current model (previously config-file connections captured the
  connect-time model, and plugin connections got method-not-found).

### Fixed

- **Kimi caching aligned with Moonshot's context-caching billing split**:
  first-party `kimi-k3` models (`moonshotai` / `moonshotai-cn` /
  `kimi-coding`) now carry `cacheWrite` equal to the input price, matching
  Moonshot's separately billed 5-minute Cache Write (previously priced at
  0, under-reporting request cost; 1-hour writes were and are 2× input).
  The Kimi Messages top-level `cache_control` now also pins an explicit
  `"ttl":"5m"` on short retention instead of relying on the server's
  undocumented no-ttl default.
- **Remote permission gate honors the prompt-injection defense**: once
  untrusted web/MCP/plugin content entered a remote session's context,
  mutating tools now always prompt the client — declarative allow rules,
  the allow-always cache and the plugin approval chain are bypassed,
  matching the TUI/rpc/ACP surfaces.

## [1.0.8] - 2026-10-01

### Changed

- **Live footer context percentage is exact mid-stream**: once the provider
  reports the prompt side of the usage (every adapter does from the first
  `message_start`, CodeBuddy included), the footer's context indicator uses
  the real per-request size — system prompt, history and tool results
  included — instead of the stale pre-run estimate plus generated output.
  Providers that only report usage in the final chunk keep the old
  output-growth approximation.

### Fixed

- **CodeBuddy post-compaction turns stall out — early stop, "tool isn't
  available" refusals, or reasoning loops**: three compounding defects in
  the JSONL session rebuild that runs on context divergence (compaction,
  history edit):
  1. the rebuilt CLI session lost its tool list — `spawn_new` starts with
     an empty list, so the resumed CLI's `tools/list` was answered with
     `[]` for the whole post-respawn turn. The model then refused ("the
     bash tool isn't available to me right now") or spun in reasoning
     loops (observed 95+ empty responses against the real CLI). The
     current tools now ride the respawn;
  2. the projection flattened every tool call/result into `[tool:name]` /
     `[tool_result:id]` text markers, so the resumed history contained
     zero real tool structure and the model mimicked the markers as
     literal text and ended its turn (the "stuck after Compacted context"
     report). Settled tool turns now project to the CLI's NATIVE
     `reasoning` / `function_call` / `function_call_result` records with
     the same `messageId`/`conversationRequestId` linkage the CLI writes
     itself — verified against the real CLI to keep calling tools after a
     compaction-shaped rebuild (new `cb_rebuild_repro` example). Only
     dangling calls (no result in the rebuilt slice) and orphan results
     still degrade to text markers, since a resumed CLI must not see
     calls it would park on;
  3. a settled tool result trailing the last assistant message forced the
     whole rebuild down the lossy transcript-replay fallback; such tails
     now ride the rebuilt prefix natively.
- **CodeBuddy `codebuddy CLI idle: no events for 5 minutes` on parallel
  tool calls**: the CLI's `stream_event` channel can drop a parallel
  tool_use block entirely (observed on CLI 2.156.0 with hy4-preview-f:
  two parallel `bash` calls streamed as one), while the CLI still
  dispatches a `tools/call` MCP frame for every call in its complete
  assistant message and awaits the whole batch. The orphan frame was
  never answered, so the CLI went silent mid-turn and the idle watchdog
  killed it five minutes later. The tool boundary now drains the rest of
  the frame burst (short idle grace) and MATERIALIZES any unpaired frame
  as a fresh parked call — complete name + arguments ride the frame;
  only the model's tool_use id is synthesized — so every dispatched
  frame gets its result and the turn continues natively.
- **CodeBuddy: the model repeats an earlier thought verbatim after a
compaction** — the same reasoning block + text re-emitted
byte-identically (observed 3×), re-running the same file reads each
time. The transcript-replay fallback (taken when a native session
rebuild has no deliverable user tail) pasted THINKING blocks into the
flattened history verbatim, and reasoning models strongly echo their
own reasoning when it reappears as plain in-context text; each echo
then landed in the next compaction's retained tail and reinforced
itself. Thinking is no longer pasted (the summary, text, and tool
markers carry the state), the replay marker now spells out that the
history is final and must not be repeated, re-answered, or re-run, and
overflow-compaction retries carry the goal recitation: that retry path
bypasses `transform_context`, so without the recitation there was no
trailing user message to deliver and every overflow compaction fell
into the lossy paste.
- **CodeBuddy: quitting tack orphans the CLI child process**: the
  provider's CLI session registry is a process-wide static (never
  dropped) and the TUI/print/compact paths exit through
  `std::process::exit` (no destructors run), so `kill_on_drop` and the
  session `Drop` impl never fired — every quit left a `codebuddy` CLI
  process behind (visible in `ps` via its `--allowedTools mcp__tack`
  argv) until its own stdin-EOF/idle handling eventually reaped it. The
  already-existing `close_all_sessions()` sweep is now wired into every
  agent-loop mode exit: TUI, print, compact, rpc, acp, mcp-serve, eval
  and serve.

## [1.0.7] - 2026-09-30

### Fixed

- **CodeBuddy crash after compaction** (`index out of bounds: the len is 0
  but the index is 0` in `codebuddy_jsonl.rs`): once context compaction
  folded every assistant reply into the summary, a native session rebuild
  had no settled prefix — it rewrote the CLI's session file to empty and
  the post-write integrity check indexed `lines[0]` on zero lines,
  panicking the provider task (and cascading into `event stream ended
  without a final result`). Empty-prefix rebuilds now fall back to
  transcript replay, and the verifier treats an empty file with zero
  expected records as sound.
- **`openai-codex` 404 on every request**: the Codex ChatGPT backend
  serves Responses under `/codex`, but the request URL was built as
  `{baseUrl}/responses`, so `https://chatgpt.com/backend-api/responses`
  answered `404 {"detail":"Not Found"}`. Both transports (SSE and the
  WebSocket path) now resolve the endpoint like TS pi's
  `resolveCodexUrl` — appending `/codex/responses`, tolerant of custom
  base URLs that already end in `/codex` or `/codex/responses`.
- **Provider endpoint URLs aligned with TS pi across the board** (a
  follow-up audit of every adapter against the upstream SDK semantics):
  - **Google Gemini 404/duplicated version path**: catalog models carry a
    version-inclusive `baseUrl` (`.../v1beta`), but the adapter appended
    another `/v1beta`. The adapter now treats an explicit `baseUrl` as
    version-inclusive (TS sets `apiVersion=""`), prefixes bare model ids
    with `models/` like the SDK's `tModel` (resource-rooted ids pass
    through verbatim, no percent-encoding), and falls back to
    `GOOGLE_GEMINI_BASE_URL` when no base is set.
  - **Google Vertex**: custom `baseUrl` is now honored in BOTH auth modes
    as a collection-scope base (`/v1` appended only when no `v<digits>` /
    `v<digits>beta<digits>` path segment is present), `{location}`-
    templated bases are ignored (TS `resolveCustomBaseUrl`),
    `GOOGLE_VERTEX_BASE_URL` overrides the default host, the
    multi-regional `us`/`eu` locations use the
    `aiplatform.<loc>.rep.googleapis.com` host, and third-party
    `publisher/model` ids expand to `publishers/<pub>/models/<id>`. ADC
    mode now requires `GOOGLE_CLOUD_LOCATION` like TS pi (the silent
    metadata-zone / `global` fallback was removed).
  - **Anthropic**: requests go to `/v1/messages?beta=true`, matching the
    SDK's beta surface used by TS pi.
  - **Azure OpenAI**: base-URL normalization now uses real URL parsing —
    azure-host detection is a hostname suffix match (no more substring
    false positives), the `/openai/v1` rewrite drops any query string,
    invalid bases are an explicit error, and empty
    `AZURE_OPENAI_BASE_URL` / `AZURE_OPENAI_RESOURCE_NAME` /
    `AZURE_OPENAI_API_VERSION` values are treated as unset (TS `||`
    semantics). The deployment-name map skips empty keys/values and stops
    the value at a second `=` like TS.
  - **Amazon Bedrock**: a standard `bedrock-runtime.<region>.amazonaws.com`
    base URL no longer overrides a configured `AWS_REGION` /
    `AWS_DEFAULT_REGION` or an ambient `AWS_PROFILE` — the endpoint is
    re-derived from the resolved region (TS
    `shouldUseExplicitBedrockEndpoint`), fixing SigV4-signed requests
    landing on the wrong regional host. Region resolution now matches the
    TS order (bedrock-service ARN → env → pinned standard base → active
    profile's `region` in `~/.aws/config` → `us-east-1`), and non-standard
    custom bases (VPC/proxy) stay pinned.

## [1.0.6] - 2026-09-30

### Added

- **`/ext` slash command**: inspect installed plugins from inside the TUI
  (`/ext` or `/ext list`) — id, load state (active/disabled/failed/
  policy-filtered), version, directory, contributed capabilities, and
  load warnings. Read-only snapshot of the session-start load; plugin
  management stays on the `tack ext` CLI.

### Fixed

- **Extension slash-commands no longer freeze the TUI for 30s**: a
  plugin whose command handler calls back into the host (`ui/notify`,
  `ui/select`, …) deadlocked against the UI loop — the loop awaited
  `commands/invoke` inline while the plugin's host request waited for
  that same loop, so nothing rendered until the 30s request timeout
  fired and the command reported `request timed out`. The dispatcher
  now runs the invoke on a spawned task and lands the result as an app
  event, keeping the loop free to answer plugin callbacks.

## [1.0.5] - 2026-09-30

### Added

- **Plugin development guide**: new `docs/plugin-development.md` (+
  zh-CN) — a hands-on tutorial across the three carriers (process /
  WASM / MCP) and the three SDK languages (Rust / TypeScript / Python):
  scaffolding with `tack ext new`, the same guardrail plugin written
  three ways, scenarios, the `extensionPaths` dev loop, and
  distribution. README and docs/features.md are synchronized with the
  v3 redesign (they still described the removed v1/v2 protocol).
- **First-class provider bridges (plugin redesign P7).** Plugins can
  serve inference **directly** — no HTTP shim between the user and the
  model. A plugin declaring `capabilities.provider.stream` registers a
  provider with `bridge: true`; its models get the reserved api kind
  `ext-provider-bridge`, appear in `/model`, and resolve like native
  providers in **all four run modes** (print/rpc/acp previously answered
  `host/registerProvider` with `ERR_METHOD_NOT_FOUND`). The streaming
  model fits the v3 peer: `provider/stream` is a fast ack, the turn's
  events ride plugin→host `provider/streamEvent` notifications demuxed
  by `streamId` with in-band terminal semantics (the `Provider`
  contract), and abort (Esc) rides `provider/streamCancel` with a 5s
  grace period before the host synthesizes a terminal error — carrier
  death and protocol violations fail-open the same way, so a
  misbehaving plugin degrades only its own provider. Bridge providers
  manage their own credentials (no `apiKey` crosses the wire); usage
  and cost pass through from the plugin's terminal message. Carrier
  matrix: process and WASI-stdio serve streams; the WIT component and
  MCP carriers reject bridge registrations (the WIT world is
  unchanged). Managed policy narrows the capability
  (`pluginPolicy.plugins."<id>".provider: false` → policy-blocked at
  load), everything is audited under the new `plugin_provider` tracing
  target (pinned at INFO in the managed auditSink filter), and load
  telemetry counts provider-bridging plugins. SDK parity: Rust
  (`PluginBuilder::provider_stream` / `ProviderEvents` /
  `ProviderStreamCx`), TypeScript (`.providerStream`), Python
  (`.provider_stream`), plus a new `on_ready` startup hook in all three
  (the registration entry point); `ext dev` scenarios gained the
  `providerStream` step (scripted cancel races included), `ext inspect`
  prints bridge registrations, and the demo plugin fixture grew a
  deterministic fake model. See docs/plugin-system.md §3.1d.
- **Provider events (`provider/event`, P7c).** The codebuddy-only
  rate-limit notifier generalized into a provider-wide channel:
  plugins (and native providers) surface rate limits and warnings by
  provider id — TUI shows the same inline notice plus a settings-gated,
  throttled desktop notification, headless modes log, and events are
  audited under `plugin_provider`. The codebuddy provider rides the
  generalized channel unchanged in behavior.

- **Plugin approval chain (`approval/review`) wired into the host.**
  When the built-in permission flow is about to prompt a human, active
  plugins that declared `capabilities.hooks.approvalReview` get first
  crack at the decision — load order, first-claim-wins, a null result
  passes to the next reviewer. Composition: deny rules → PreToolUse
  hook decisions → mode gate → allow rules/cache → **plugin approval
  chain** → PermissionRequest hooks → user prompt, so the chain only
  ever sees calls that would prompt. Claimed `allow`/`reviewed`
  approve one-shot (nothing persists into allow-always state; the two
  actions stay distinguishable in the audit event), `askUser` defers
  to the built-in prompt, and reviewer errors — including
  `unsupported_capability` from carriers without the method — degrade
  to pass (fail-open). Claims/passes are structured tracing events
  (target `plugin_approval`) for managed `auditSink` deployments.
  Wired in the TUI and rpc surfaces; acp/remote-host prompts are a
  documented follow-up. Resolves roadmap open question #6; see
  docs/plugin-system.md §3.1c.
- **Subagent plugin inheritance (`subagents.inheritPlugins`).**
  Subagent child loops used to see no plugin surfaces at all — a
  spawned subagent ran straight past guardrail plugins' `beforeToolCall`
  verdicts. The new settings key (`none | hooks | full`, default
  `hooks`) shares the parent's loaded plugins in-process: `hooks` runs
  plugin hook bridges inside the child (after its `permissions.deny`
  rules, matching surface chain order); `full` additionally adds plugin
  tools to the child tool set (agent-definition `tools` whitelists
  still narrow the combined set); `none` restores the legacy behavior.
  The key layers like any settings key, so managed settings can pin
  it. Resolves roadmap open question #5; see docs/features.md
  "Plugin inheritance".
- **Plugin redesign P6 — distribution + observability.** Curated
  marketplace startup sync: `pluginMarketplaces` (global/managed
  settings layers) declares catalogs kept fresh in the background —
  git transport degrading to the forge's https archive, fingerprint
  short-circuit, cross-process lock, backup/rename/swap activation,
  and a failing sync never blocks startup (`tack ext marketplace sync`
  is the manual form). Catalog v2 entries gain `installation`
  (`available | not-available | installed-by-default`, the latter
  auto-installed by the sync) and an inline `manifest` for rich
  listing; unknown entry keys warn and skip. Bundle archives are the
  air-gapped unit: `tack ext bundle pack` writes a deterministic
  `<name>-<version>.tgz`, and `tack ext install <file.tgz>` extracts
  it under hostile-input rules (no links, no traversal, size caps)
  into the normal store. Load telemetry emits counts by outcome
  (`active | disabled | failed | policy-filtered`) with error classes
  (`manifest | handshake | register | policy | store`, target
  `plugin_load`) and persists `extensions/last-load.json`, which
  `tack doctor` reads to report load failures with causes, lock
  drift, policy-filtered entries, and WASM component support. The
  metrics sidecar lets Level-3 plugins emit telemetry untrusted: a
  declare-at-initialize schema (validated all-or-nothing), a
  host-provided scratch file (WASI-stdio WASM: dedicated audited
  preopen), and strict drain validation (≤64 KiB / ≤100 lines, exact
  dimension sets, finite values, dedup) before measurements enter
  telemetry with plugin attribution (target `plugin_metrics`); the
  Rust SDK gains `MetricsRecorder`. See docs/extensions.md §5, §10,
  §11.
- **Plugin redesign P5 — enterprise plugin policy.** The managed
  settings layer gains a `pluginPolicy` key: `managedPluginsOnly`
  restricts loading to plugins explicitly named in the managed
  `plugins` map; `allowedSources` is a source allow-list (`git` exact
  URL with optional `ref` pin, `hostPattern` regex over the source
  host, `local` directory roots); per-plugin `enabled` wins over the
  user/project layers in both directions, and per-plugin
  `tools`/`mcpServers` are narrow-only intersections with what the
  plugin registers. Policy is enforced twice: at install time (source
  check before any clone/network access; `managedPluginsOnly` and
  managed-disabled checks after manifest parse, before activation;
  `ext upgrade` re-checks) and at load time (discovery filter with a
  lockfile/dir origin backstop, plus registration-time narrowing).
  Blocked plugins stay visible as rows in `tack ext list`
  (`policy-blocked (<reason>)`), every decision is audit-logged with
  the rule and its origin layer (shipped via the managed `auditSink`
  when configured), and `tack ext enable|disable` warns when the
  managed layer pins the opposite value. See docs/extensions.md §9.
- **Plugin redesign P4 — Level-2 MCP server plugins and the WIT
  component WASM carrier.** An `extension.json` with `carrier: "mcp"`
  and one `mcpServer` entry (mcp.json shape: stdio, Streamable HTTP, or
  legacy SSE) makes an MCP server *the plugin* — no tack-RPC process is
  spawned. The host adapts the server's tools, `list_resources` /
  `read_resource` meta-tools, and `prompt__<name>` prompt tools into the
  plugin's capability list with full plugin identity: `ext__<plugin>__
  <tool>` naming, attribution, policy, hook interception, and the
  untrusted-content defense (results wrapped in `<untrusted_content>`,
  permission elevation) apply exactly as for config-file MCP servers.
  stdio servers run with the extension directory as cwd; elicitation
  follows the run mode (sampling is a documented non-goal for plugin
  connections).
- **WIT component WASM carrier** (`tack:plugin@0.3.0`,
  `protocol/wit/tack-plugin.wit`): `carrier: "wasm"` now auto-detects
  the module format — WIT components are driven via typed
  `tack:plugin/tools` / `tack:plugin/hooks` exports with JSON-string
  payloads (the OpenRPC schema stays the single source of truth), while
  WASI-stdio core modules keep the debug-carrier path unchanged.
  Components are capability-free by construction (the world imports no
  WASI; fs/env/args grants are ignored with a warning), calls are
  synchronous with per-call fuel/wall-clock/memory limits, and interface
  subsets are valid plugins (a hooks-only component exports just
  `tack:plugin/hooks`). New example:
  `examples/extensions/hello-component/` (hand-written component WAT).
- Plugin tools may now return image blocks to the model (previously
  text-only), for MCP and tack-RPC carriers alike.

### Changed

- **web_search defaults to Bing and the keyless backends back each
  other up.** The default `webSearch.provider` is now `bing` (was
  `duckduckgo`), and the two keyless scrape backends (`bing` /
  `duckduckgo`) automatically fall back to each other when the
  configured one is unreachable from the current network or returns an
  empty (bot-walled) page — duckduckgo.com is blocked outright on some
  networks, which previously made web_search dead on arrival there.
  Keyed backends (`brave`/`tavily`/`exa`) are unchanged.
- **Plugin system rework (redesign P3): the ExtensionManager now speaks
  tack-RPC v3** and the v1/v2 NDJSON protocol is removed. Plugins are
  identified as `name@source` (marketplace name, or reserved
  `user`/`project`/`local`); installs land in a versioned store
  (`~/.tack/agent/extensions/store/<source>/<name>/<version>/`, active =
  `local` else highest semver) with atomic stage-verify-swap-rollback
  installs and fingerprint-idempotent upgrades. The lockfile is v2 (v1
  auto-upgraded in memory: bare keys become `name@user`); legacy flat
  `extensions/<name>/` installs keep loading. Load failures are
  first-class state (`LoadedPlugin{id, enabled, error}` — broken or
  disabled plugins are visible in `ext list` instead of vanishing). New
  CLI: `tack ext enable|disable <id>` (persisted as settings
  `plugins."<id>".enabled`), `tack ext upgrade [id]`, richer `ext list`
  (id/state/version/layout). New manifest fields: `version` (semver,
  becomes the store version), `failMode` (hook failures block). Git
  installs/upgrades run with a scrubbed git environment.
- Deliberate surface reductions with the v3 switch: plugin-registered
  shortcuts, `ui.set_status`, and the v1 `session.*` control methods are
  gone (v3 keeps `session/get` + `session/sendUserMessage`); lifecycle
  event names are camelCase now (`agentStart`, `turnEnd`, …). The hidden
  `tack ext-demo-plugin` command and the v1 example extensions
  (hello-js, git-checkpoint, handoff, protected-paths) were removed; the
  WASM examples were ported to v3.

### Added

- tack-RPC v3 groundwork (plugin system redesign P0, see
  `docs/plugin-roadmap.md`): `protocol/tack-rpc.openrpc.json` is the new
  schema-first definition of the host↔plugin protocol (JSON-RPC 2.0,
  capability namespaces), and `cargo run -p xtask -- codegen` generates
  the Rust types (`tack_ext::rpc3`) from it, with a CI freshness check.
  Existing v1/v2 plugins are unaffected — the v3 protocol is not wired
  into the host yet.
- tack-RPC v3 host core and Rust SDK (redesign P1):
  `tack_ext::v3::{JsonRpcPeer, HostClient}` implements the transport-
  agnostic JSON-RPC 2.0 peer (both-directions requests, `$/cancelRequest`,
  timeouts, dead-peer semantics) plus the typed host-side client for every
  capability namespace, and the new `tack-ext-sdk` crate lets Rust plugin
  authors build a Level-3 plugin with a builder API (tools, commands,
  before/after hooks, context transform, approval review, lifecycle
  events, widgets, autocomplete, config/metrics declarations, and a typed
  host client for ui/exec/session/snapshot/config services) without ever
  seeing an envelope. See `crates/tack-ext-sdk/examples/hello_rpc3.rs`.
  The v1/v2 protocol is still the live one; the ExtensionManager switch
  and v1/v2 removal land with the loader rework.
- tack-RPC v3 language SDKs and dev tooling (redesign P2):
  - `sdk/typescript` (`@tack/plugin`) and `sdk/python` (`tack-plugin`):
    zero-dependency SDKs with the same builder/handler surface as the
    Rust SDK; their protocol types are generated from the OpenRPC schema
    by `xtask codegen` (freshness-checked in CI, plus node/python test
    jobs).
  - `tack_ext::v3::V3Process`: the v3 process carrier (spawn, sensitive
    env stripping, stderr forwarding, graceful shutdown).
  - New dev subcommands speaking v3 directly: `tack ext new <dir>
    <rust|ts|python>` (scaffold), `tack ext inspect <dir>` (handshake +
    capability dump), `tack ext dev <dir> [scenario]` (run against a JSON
    scenario, or stream plugin logs), `tack ext test <dir> [scenario]`
    (assertions with recursive subset matching and scripted
    plugin→host answers; non-zero exit on failure).

### Fixed

- **Plugin security hardening (second post-redesign review).**
  - ACP sessions ordered plugin `beforeToolCall` bridges AFTER the
    permission layer, so a plugin could rewrite a command the human had
    already approved (and past `permissions.deny`). Plugin bridges now
    run BEFORE deny rules and the prompt in ACP too — every surface
    (TUI/rpc/print/acp/subagent) sees the final post-rewrite arguments.
  - Provider-bridge trust boundary: plain (non-bridge)
    `host/registerProvider` now requires the new declared
    `capabilities.provider.register` + managed policy (previously
    ungated — any plugin, even a sandboxed one, could register HTTP-shim
    providers); registrations whose id collides with a built-in
    provider are rejected (a plugin can no longer shadow e.g.
    `anthropic` and redirect its traffic); `apiKeyEnv` is no longer
    resolved from the HOST environment for plugin-registered providers;
    plain registrations are revoked when the plugin dies or is shut
    down; `provider/event` notifications are accepted only for provider
    ids the emitting plugin actually registered. SDK parity: all three
    SDKs gained a `provider_register`/`providerRegister` builder knob.
  - The WIT component carrier now resolves the version-qualified
    interface names real toolchains emit (`tack:plugin/tools@0.3.0`,
    falling back to the bare names for hand-written guests) —
    wit-bindgen/cargo-component guests actually load now — and a guest
    built for a different WIT version gets an error naming both
    versions instead of a misleading "exports neither" failure.
  - Managed-control-plane escape hatches closed: `TACK_MANAGED_SETTINGS`
    is honored only in debug/test builds (release binaries ignore it),
    and the project `.pi/settings.json` `plugins."<id>".enabled` map is
    only read for trusted projects — an untrusted clone can no longer
    disable your guardrail plugins. Managed policy can now also strip a
    plugin's `hooks` capability (`pluginPolicy.plugins."<id>".hooks:
    false`) while keeping its tools, and the `mcpServers` narrowing
    list matches an MCP-carrier plugin by id or bare name.
  - Approval integrity: rpc mode honors PreToolUse
    `permissionDecision: "ask"`/`"allow"` verdicts (previously recorded
    into a map nobody read, letting the plugin approval chain approve a
    call a shell hook had escalated); allow-always approvals for
    `ext__*` tools now bind the loaded plugin version — a plugin
    upgrade invalidates stale approvals instead of applying them to
    unreviewed code (permissions.json gained an additive
    `extToolVersions` key; legacy ext__* entries are ignored).
  - v3 protocol robustness: plugin tool calls are no longer killed by
    the 30s default RPC timeout (they run until the turn cancels them,
    and cancellation now reaches the plugin via `$/cancelRequest`);
    graceful shutdown of a hung plugin costs ~5s instead of ~32s and
    plugins shut down concurrently; a write failure on the wire marks
    the peer dead instead of desynchronizing NDJSON framing; inbound
    requests/notifications are concurrency-capped (a flooding plugin is
    disconnected); requests with unparseable ids get `-32600` instead
    of being silently downgraded to notifications; duplicate request
    ids are rejected; plugin-provided result `details` survive on
    text-only tool results; `transformContext` serialization failure
    leaves the context unchanged instead of silently truncating it.
  - SDK robustness: Python plugins no longer die on NDJSON lines over
    64 KiB (asyncio default limit — now 16 MiB like Rust/TS); the
    TypeScript peer survives write failures (was an unhandled
    rejection = process crash) and ignores non-object lines like the
    other peers; the Rust SDK answers pre-`initialize` requests with a
    protocol error instead of panicking-and-dropping.
  - Distribution hardening: concurrent same-process installs no longer
    share one `.staging-<pid>` directory; a corrupt
    `extensions-lock.json` fails CLOSED when `extensionLockRequired`
    is set and is backed up before any rewrite (pins survive);
    marketplace http client re-validates every redirect hop (no
    https→http downgrade) and archive-fallback sync tries the
    remaining URL/ref candidates when one serves an undecodable body;
    extracted archive file modes are masked to `0o755` (no
    world-writable plugin code); plugin metrics declarations cap the
    operation count; MCP-carrier plugin servers no longer inherit the
    host's credential environment variables (parity with the process
    carrier); a WASM manifest `module` path can no longer escape the
    extension directory; `tack ext remove --local` rejects path-like
    names; `ext dev` rejects a non-object `providerStream` step
    instead of panicking.
- **Plugin security hardening (post-redesign review).**
  - Pinned marketplaces now REFUSE an unsigned replacement catalog
    (previously only warned) — a signature-stripping downgrade can no
    longer void the TOFU pin and push code via `installed-by-default`.
  - The plugin approval chain no longer approves mutating calls once
    untrusted web/MCP content entered the context (the human is asked,
    matching the distrust already applied to allow rules/allow-always),
    and a PreToolUse `permissionDecision: "ask"` verdict now forces the
    human dialog past the chain. `askUser` no longer terminates the
    chain: every reviewer is consulted, the first `allow`/`reviewed`
    claim wins.
  - Plugin `hooks/beforeToolCall` bridges now run BEFORE the permission
    layer in every surface (TUI/rpc/print/subagent), so declarative
    deny rules, the mode gate, the approval chain, and the prompt
    dialog all see the FINAL post-rewrite arguments — a plugin rewrite
    can no longer smuggle content past deny rules or an approval.
  - MCP-carrier plugins now time out like the process carrier (30s per
    call, 15s connect+initialize): a wedged MCP server fails the call
    instead of hanging the agent turn or the whole startup. ACP turns
    wrap MCP-carrier plugin (and config-file MCP) tool output as
    untrusted and re-prompt for mutating calls, closing the ACP gap in
    the prompt-injection defense.
  - Managed plugin policy: a malformed managed-settings file now logs a
    loud warning that the policy is INACTIVE (previously silent);
    managed audit targets (`plugin_policy`/`plugin_approval`/
    `plugin_metrics`/`plugin_load`) are pinned at INFO for the managed
    auditSink so a user-set log level cannot suppress them; `ext
    upgrade` re-checks the per-plugin policy gate, not just the source
    list; `hostPattern` rules match credential-embedded and `ssh://`
    git URLs (userinfo is stripped before matching); install-time deny
    audit events carry the plugin/source in `subject`.
  - The extensions lockfile is written atomically and read-modify-write
    sequences take a cross-process guard — concurrent tack processes
    (e.g. background marketplace default-installs vs `ext install`)
    can no longer tear the JSON or lose each other's entries.
  - All plugin-store git invocations (clone/checkout/rev-parse/status)
    now scrub the inherited git environment (`GIT_DIR` and friends):
    running tack from a git hook no longer misreads other repos, which
    previously recorded wrong lockfile commits and falsely reported
    checkout drift for every git-installed plugin at startup.
  - Plugin metrics scratch files are unique per live session/process
    (concurrent sessions no longer truncate or double-drain each
    other's sidecar), the shutdown drain flushes a trailing partial
    line instead of dropping it, and ACP sessions shut their plugins
    down (graceful stop + final drain) when the client connection ends.
  - Marketplace sync: tag/sha-pinned git catalogs fingerprint cheaply
    again (a sha pin needs no network round-trip at all) instead of
    full-cloning every startup; `catalog.json?token=…` URLs classify
    correctly; a missing live catalog self-heals from its `.bak`;
    stale sync locks are reclaimed race-free; `ext marketplace add`
    caps the catalog download; leaked `.staged-*.json` files no longer
    appear as phantom marketplaces.
  - Smaller correctness fixes: `tack ext bundle pack` rejects path-like
    manifest versions instead of writing outside the cwd; duplicate
    sanitized plugin tool names now warn and skip instead of silently
    shadowing; a disabled plugin with a broken manifest reports
    "disabled" instead of a spurious "failed"; the v3 peer no longer
    leaks completed incoming-request handles and reports local
    cancellation distinctly; BOM-saved component WAT routes to the
    component carrier; dead-at-handshake MCP/component carriers report
    Dead instead of registering as loaded.
- `tack ext new`'s scaffold README no longer claims the session loader
  still speaks v1/v2 (it has spoken v3 since P3); it now points at
  `extensionPaths` for the live dev loop and at the new guide.

## [1.0.4] - 2026-09-27

### Added

- `ask_user` multi-select questions: setting `multi_select: true` on a
  multiple-choice question turns the TUI dialog into a pick-several
  checkbox list (space toggles, enter confirms, at least one option
  required; no "Other…" free-text escape). The tool result reports all
  selected labels as the answer.

### Fixed

- `ask_user` now tolerates multiple-choice options sent as bare strings
  (`["A", "B"]`): argument preparation rewrites them into option objects
  (`[{"label": "A"}, ...]`) before schema validation, so a well-meant tool
  call is no longer rejected with `"A" is not of type "object"`.
- Markdown tables in the TUI now render with full box-drawing borders,
  matching TS pi: a top border (`┌─┬─┐`), a horizontal separator under the
  header and between every body row (`├─┼─┤`), and a bottom border
  (`└─┴─┘`). Previously only vertical bars and a single plain rule under
  the header were drawn, so tables had no horizontal lines. Cells are now
  padded with a space on both sides (`│ cell │`), keeping the border
  junctions aligned with the interior bars.

## [1.0.3] - 2026-09-27

### Added

- `ask_user` tool: the agent can pause mid-run and ask the user structured
  questions — 1–4 per call, multiple-choice (2–4 options with descriptions,
  plus an "Other…" free-text escape) or free-text when options are omitted.
  The TUI walks the questions one dialog at a time; Esc dismisses the batch
  and the tool result tells the model to decide on its own. Headless modes
  (print/rpc/acp/serve) and subagents register the tool without an
  interactive handler, so calling it there returns an in-band "no
  interactive user" message instead of blocking forever (same policy as MCP
  elicitation decline).

## [1.0.2] - 2026-09-27

Repository relocation plus a bilingual documentation restructure — no
functional changes. The project moved from `sufar/tack` to `Tack-AI/tack`
after the GitHub account rename.

### Changed

- `tack update` now defaults to the new `Tack-AI/tack` release repository
  (`TACK_UPDATE_REPO` and the `updateRepo` setting still override). Older
  binaries keep finding updates through GitHub's username-rename redirect.
- All repository references — README, SECURITY.md, docs, ACP registry
  metadata, CI examples — point at the new location.
- Every document under `docs/` now ships in two languages: `foo.md` is the
  English canonical, `foo.zh-CN.md` the Chinese version (previously most
  docs were Chinese-only). Cross-links, nav headers, and the
  `README.zh-CN.md` doc index were updated to match.

### Added

- `AGENTS.md`: repo guidance for AI coding agents (layout, CI-matched
  commands, testing rules, compatibility constraints).

## [1.0.1] - 2026-09-27

v4 session storage upstream-alignment fixes and pi interoperability.

### Fixed

- v3→v4 migration: a compaction's `systemMessage` is now preserved on the
  rebuilt-tail path too (previously only on checkpoint compactions).
- v3→v4 migration: the imported usage row now sums the optional
  `cacheWrite1h`/`reasoning` token classes, matching upstream `addUsage`.
- v3→v4 migration: records whose payload no longer fits the typed schema
  (unknown message roles, missing fields) are preserved as
  payload-carrying custom entries instead of aborting the whole
  migration; a record needed by a compaction tail still contributes its
  raw message payload.
- v3→v4 migration: compactions with neither a checkpoint tail nor a
  reachable `firstKeptEntryId` now fail loudly instead of silently
  producing an empty (context-truncating) tail.
- v3→v4 migration: unparseable timestamps fall back to the nearest known
  time instead of aborting; empty-string session names are skipped and
  empty-string labels count as cleared (upstream truthiness rules);
  non-string `parentId` is a hard error instead of a silent re-root;
  pass 2 re-verifies the header identity.
- v4 message payloads: `branchSummary` messages encode a root source as
  `fromId: null` (the v3 entry-level `"root"` sentinel no longer leaks
  into v4 retained tails); pre-fix files remain readable.
- Forks of pi-written sessions: upstream `pi.*` namespaces now follow
  upstream projection rules — operation/pending/result state is excluded
  and lane state resets to idle instead of crossing the fork verbatim.

### Added

- `pi.*` read fallback: opening a pi-written v4 session resumes from
  pi's branch tip, lane configuration, session name and labels
  (`tack.*` rows win once present; tack never writes `pi.*`).
- `docs/session-v4-protocol.md`: the normative message-v4 JSONL
  wire-format specification.

## [1.0.0] - 2026-09-26

First stable release. Tack is a Rust reimplementation of the TypeScript pi
coding agent — wire- and storage-compatible, with the same session files
(transparent v1–v4 migration), RPC/ACP wire protocols, provider registry and
model catalog, and CLI flags.

### Highlights

- Interactive TUI, headless print mode, ACP editor integration (Zed,
  JetBrains, …), JSONL RPC mode.
- Remote sessions: `tack serve` over TCP/WebSocket/TLS with token auth;
  attach from `tack client` or the embedded browser client.
- 42 built-in providers (40 mirroring TS pi, plus zero-config local ollama
  and llama.cpp) with the full 1130-model catalog embedded.
- Background tasks, LSP navigation & diagnostics, file checkpoints,
  persistent memory, sub-agents with worktree isolation, cross-session
  search, cron, OS sandbox, declarative permissions, MCP client and server,
  eval framework.
- Extensible via subprocess plugins (NDJSON/JSON-RPC) or sandboxed WASM,
  plus Claude-Code-compatible lifecycle hooks.
- `tack update` self-update from `tack-v*` GitHub releases; private by
  default (no telemetry).


