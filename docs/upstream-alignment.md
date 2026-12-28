# TS pi → Tack Upstream Alignment Tracking

**English | [简体中文](upstream-alignment.zh-CN.md)**

Tracks how the evolution of [earendil-works/pi](https://github.com/earendil-works/pi)
(the TypeScript original) is aligned in Tack. Update this document after every
upstream sync.

## Current baseline

| Item | Value |
| --- | --- |
| Upstream repo | `/data/github/pi` (origin: earendil-works/pi) |
| Aligned-to commit | `10d1ad621f9dc4b6c441221f14057a770d1d0fa2` (2026-09-21, `feat: add transactional replicated state`) |
| Reviewed-through commit | `295ba95efc37` (2026-12-26, `fix(pi-roam): the rc-scratch recipe's icon is one of Pi Roam's set`) |
| Alignment date | 2026-09-21 |
| Tack version | v1.0.25+ (unreleased) |
| Scope decision | Code Mode is **not** developed (2026-11-28); see the 2026-11-28 triage |

## Sync process

1. (Automatic) Every Monday at 04:17 UTC,
   [.github/workflows/upstream-delta.yml](../.github/workflows/upstream-delta.yml)
   runs `scripts/upstream-delta.sh` to generate an upstream-delta review
   report: when there are new commits it appends to the tracking issue whose
   title contains `[upstream-delta]` (creating one if none exists), and the
   full report is also stored as a workflow artifact. Manual review starts
   from the report in the issue.
   To generate the report locally:
   `UPSTREAM_REPO=/path/to/pi scripts/upstream-delta.sh`
   (`UPSTREAM_REPO` points at a local clone of upstream pi; if unset it is
   cloned from GitHub).
2. Evaluate each commit in the report: land directly / borrow the design /
   no follow-up (record the reason). To see original commit details:
   `git -C "$UPSTREAM_REPO" fetch origin &&
   git -C "$UPSTREAM_REPO" log --oneline <last-baseline>..origin/HEAD`.
3. After landing items, update this document's baseline and item statuses.
4. The model catalog (`crates/tack-ai/catalog.json`) is converted from the
   published `@earendil-works/pi-ai` npm package
   (`npm pack @earendil-works/pi-ai@latest`; data in
   `dist/providers/data/*.json`). Run
   `python3 scripts/refresh-catalog.py /path/to/package/dist/providers/data`
   to rebuild it deterministically. The converter keeps only chat models on
   implemented APIs, reports every skipped classifier/image/unsupported
   protocol entry, and makes `supportsStrictMode` explicit on every
   OpenAI-completions model. Note that routing rules merged after a
   release must be overlaid manually (see the Copilot entry from 2026-09-08).

## 2026-12-28 upstream landing (v1.8.0–v1.12.0)

Targeted review through `295ba95efc37` and the published pi-ai 1.12 data.
This is a mainline feature/correctness landing, not a full review of every
Pi Roam, chord, durable, or experimental commit. Code Mode remains out of
scope.

| Upstream commits / data | Tack landing |
| --- | --- |
| `a9ee7a3580`, `5531da4d6b`, `4bd98dd630`, `b9aae35961` | OpenAI reasoning signatures/indexes, URL-safe Gemini signatures, OpenRouter native stop reasons, and Codex continuation with changing output limits. |
| `db5ee1b18e`, `e67240c1fb`, `84975815b4`, `e2e8a4fb23`, `4240517b50` | Exact retry/overflow additions and non-strict Groq tools. |
| `a777bd5ff2` | Radius credentials record their issuing gateway and refuse cross-gateway token use before network I/O. |
| `0f4cef67ba`, `ab4f5645a9` | Bounded Claude strict-prefer fallback plus catalog-driven Gemini thinking/tool-call-ID behavior. |
| pi-ai 1.12 | Deterministic conversion to 1,762 chat models across 42 providers; 122 classifier, 92 image, and five Google Interactions entries are explicitly excluded. Defaults follow the current coding-agent table. |
| `c97567e53d`, `9a71cb5697`, `ab248388f6` | Actionable missing-tool errors for deferred pools and a per-request, late `<model>` prompt section. |
| `49e0b00656` | tack-RPC 3.3 `session/appendUsage`, v3 usage entries and v4 ledger mapping, plus built-in subagent usage in totals/stats/export. |
| `119d5c9e15`, `9171697c0d` | OSC 8 local file links with `markdown.showLinkUrls`; embedded `mcp.json` schema and `tack mcp schema`. |
| `266d816b65`, `6e65e748cd`, `93b64ba7fd`, `1de78bdf0c` | llama.cpp template effort levels and generic model `label`/`rank`; llama preset/draft classification is not added. |
| `daedfce412`, `771646c50f` | Cost-paced content frames and incremental Editor layout. Unchanged rows/components and undo caps were already covered locally; resize/cursor wrap-count regressions found during review were fixed with dedicated tests. |
| `74be1a0143`, `b6ec420980`, `0eff2eb149`, `d1c51309ef` | Exact-first file lookup with full Unicode NFD, `file://` decoding, and image-source naming. The upstream plain-path `@` completion change is deliberately not copied because tack uses `@path` for attachments. |

Pi Roam, kept terminals, remote HTTP, Google AI Ultra, classifier/image
registries, and Code Mode are independent product projects, not part of this
landing. The aligned-to baseline remains unchanged; this updates only the
reviewed-through marker.

## 2026-11-28 upstream delta triage (9c4652688 → 356d346e4)

This is a **second targeted triage, not a completed alignment batch**. It covers
the `v1.6.1`/`v1.7.0` and unreleased changelogs of every mainline package plus
targeted code checks in this tree; it did not review all 861 commits. The
aligned-to baseline therefore stays at `10d1ad621`, and the outstanding work is
consolidated in "Consolidated backlog" below.

| Item | Value |
| --- | --- |
| Review target | `356d346e48a8c88f59e92981b20ffe30245cc39f` (2026-11-28, `feat(mcp,coding-agent): support the stateless MCP protocol 2026-07-28`) |
| Delta since `9c4652688` | 861 commits, 738 non-merge: `p3` 360, `chord` 239, `coding-agent` 48, `ai` 47, `p2` 27, `tui` 10, `env` 5, `mcp` 3, `durable` 1 |
| Tack reviewed at | v1.0.22+ (`6da9f01`) |
| Verification level | Changelog/source comparison and targeted code reads; no live-provider or real-terminal runs |

The delta is dominated by the experimental `p3`/`chord` work (599 of 738
non-merge commits). The stable mainline moved about 113 scoped commits, mostly
provider-compatibility and cache work; no new architectural surface was added
outside MCP.

### Scope decision: Code Mode is not developed

Tack will not build Code Mode. This withdraws the 2026-11-22 candidate
"Non-persistent Code Mode MVP", delivery-order item 6 of that batch, and its
compatibility constraint 5. A local experiment
(`6c330d3 feat(tools): add opt-in codemode programmatic tool composition`) is
unmerged and stays out.

Consequences to keep consistent:

- MCP `exposure: "codemode"` / `"codemode-deferred"` stay mapped to `"deferred"`;
  `docs/configuration.md` already states this.
- `pi-image` / `pi-decision` are reachable only through Code Mode upstream.
  Without Code Mode they need a plain tool surface before they are worth a port,
  so they are not part of this backlog.
- Upstream "durable Code Mode replay" stays out of future plans as well.

### Provider and tool correctness candidates (small, batch together)

| Upstream commit | Candidate | Tack finding | Cost |
| --- | --- | --- | --- |
| `c717e647d` | MCP: match responses that echo numeric request ids as strings | rmcp 3.9 performs its own request-id matching; verify with a fixture instead of reimplementing. | S |
| `12286` | Copilot Responses strict semantics: send `strict: false` for tools without JSON-schema constrained sampling, `strict: true` for the ones with it | `openai_responses.rs:434` omits `strict` entirely when strict mode is unsupported, and Copilot reads an omitted field as strict — the upstream bug. Verify per flavor and emit the explicit boolean. | S |
| `12269` + `12361` + `12437` | Codex/OpenAI thinking continuity: send level changes as `configuration_update` items, start at the selected level, pin effort to the initial selection | `openai_responses.rs` sets a top-level `reasoning.effort` on every request and has no `configuration_update` item, so every level change invalidates the cached prefix. | M |
| `ede8bdca0` + `12418` | Copilot `reasoning_opaque` replay in `openai-completions`, and reasoning state across turns | Tack replays `reasoning_details`/`reasoning_content`; verify the Copilot opaque field survives instead of silently dropping thinking state. | S–M |
| `12227` + `12206` + `12240` + `12407` + `12434` + `12455` | Retry additions: in-stream Anthropic `api_error`, `finish_reason: "error"`, OpenRouter empty stops with a failing `native_finish_reason`, gateway partial-response wording, Cloudflare 525, "request rate increased too quickly" | Tack's batch-three classifier already covers the earlier patterns; these are additive entries in the same tables. | S |
| `12438` | Overflow detection must not match inside longer identifiers (`plugin_request_too_large`) | Tack's `overflow.rs` matches substrings today; anchor the new and existing markers on token boundaries. | S |
| `12502` | Report HTTP error responses to `after_provider_response`, once per retried attempt | `provider_events.rs` wraps the stream and fires once, after the adapter's own retry loop, with `stopReason`/`errorMessage` but no HTTP status or headers. Extensions cannot see `retry-after` and never see the failed attempts. | S |
| `12523` + `12164` | Report invalid `models.json` and unresolvable `!command` stored credentials in every mode | Tack deliberately tolerates malformed settings (batch-seven difference). Add per-field diagnostics to print/RPC/ACP without turning tolerance into a hard failure. | S–M |
| `10585` + `12452` + `8209929fb` | Never lose truncated output when the full-output temp file cannot be written; report the reason | `accumulator.rs` sets `full_output_path` only on a successful persist, and `bash.rs` then prints `Full output: ` with an empty path. Keep the text and add a reason field. | S |
| `11861` | Prompt-template argument quoting: apostrophes inside words, unmatched quotes, escaped quotes | `parse_command_args()` opens a quote on any `'`/`"`, so `doesn't` swallows the rest of the line and `\"` cannot be escaped. Direct port of the fixed parser. | S |
| `12446` | `wl-copy` needs an explicit `text/plain` MIME type | `clipboard.rs` runs `wl-copy` with no arguments; managers such as Klipper drop MIME-sniffed guesses such as `application/x-ruby`. | S |
| `#9442` (`1.5.1`) | `compat.promptCacheKeyMode` (`auto`/`enabled`/`disabled`) | Tack always sends `prompt_cache_key` when a session id exists; endpoints that reject the field have no switch. | S |
| `#12321` (unreleased) | `compat.supportsStrictMode` for the Google APIs; prefixed Gemini 3+ ids get strict tools, tool-call ids, and images in function responses | The prefix half is already covered (`gemini_major_version()` matches `vendor-gemini-4-argon` unanchored). What is missing is the `compat.supportsStrictMode` override for Gemini 3+ models served under ids without the version. | S |
| `#10741` (already landed) | `system` role for non-OpenAI OpenAI-compatible hosts | Landed in the second 2026-11-22 batch; upstream re-confirmed it in 1.6.0. No action. | — |

### TUI, platform, and small fixes worth batching

| Upstream commit | Candidate | Tack finding |
| --- | --- | --- |
| `12548` + `12597` + `ed0f27d62` | Kitty images: signed 32-bit ids (Konsole), append without a full redraw in regular mode, keep images after a full redraw | `tack-tui/src/image.rs` allocates ids and the main screen clears on append; verify the id range and the regular-mode clear path. |
| `12279` | `/tree` navigation must not re-add branch prompts to Up-arrow history | Tack's tree commands do not appear to touch prompt history; verify rather than port. |
| `27157503e` + `12518` + `b882d08f3` | Follow-up submit applies the open autocomplete; key hints name the configured keys | Tack has rebindable keys; verify the follow-up submit path and the `!` cancel hint. |
| `12634` + `12553` + `12408` | WSL detection via `/proc/version`, Windows Ctrl+Break shutdown, Git Bash discovered through `git var GIT_SHELL_PATH` | Batch four covers SIGHUP/SIGTERM/`CTRL_CLOSE_EVENT` but not Ctrl+Break; Windows Git Bash discovery is PATH-order based. |
| `#11738` (`1.5.1`) | Resize images in steering/follow-up messages like idle prompts | Check that `tack-ai/src/images.rs` runs on the steering path too. |
| `#12324` | Mermaid diagrams wider than the terminal explain how many columns they need | Tack already renders Mermaid; this is a one-line notice, land it with the Mermaid upgrade below. |

### Capability and architecture candidates

| Priority | Upstream commit / source | Candidate and recommended shape | Cost |
| --- | --- | --- | --- |
| High — protocol parity | `356d346e4` | **MCP `2026-07-28` stateless revision.** Try `initialize` first so earlier servers see no change; switch to `server/discover` only for servers that reject `initialize`; add `protocol: "auto"` / `"2026-07-28"` to `mcp.json`; support multi round-trip requests and the `Mcp-Method`/`Mcp-Name`/`Mcp-Param-*` headers. rmcp 3.9 already exposes `ProtocolVersion::V_2026_07_28` (`has_initialize() == false`) and keeps `LATEST_WITH_INITIALIZE = 2025-11-25`, so this is client wiring plus config, not a new protocol implementation. | M |
| High — cost | `c596d09d9` + `3390bd936` + the `1.6.x` idle policy | **Prompt cache warming.** `cacheWarming: "idle"` default (also warm between runs for up to 30 minutes when a refresh is expected to pay for itself), `"streaming"` opt-in for the old behavior, one cumulative `Cache warmed: $…` line, and `disableContinuation` so warming never touches a message thread. Tack has none; the policy (per provider/model eligibility, cost estimate, budget) is the real work. | L |
| High — latency | `a758f3ae4` + `11545` | **Anthropic message threads.** Send only new messages when valid, fall back to the full request after earlier context/tool changes, clean up per-session resources, and keep warming/summaries off the thread. Tack has no Anthropic-side continuation state. | L |
| Medium — cache | `12316` | **Keep the Copilot prompt cache across thinking-level and tool changes.** Supported Claude 5.x models keep the cache on tool changes, GPT-6 models on effort changes, and Copilot Claude gains cache warming. Extends batch seven's affinity work; needs the provider's `configuration_update` and inline-tool paths. | M |
| Medium — terminal integration | `cf419553d` + `145785f0d` + `dd71a6fc7` | **Program Resume Protocol (OSC 7577).** Report `tack --session <id>` to terminals that set `OSC7577_TOKEN`, repeat `--agent-dir` and the restriction flags as typed, and strip the token from every child environment. Tack already has `--agent-dir`; the missing parts are the protocol reporter and the flag replay. | M |
| Medium — terminal integration | `12439` + `12487` + `12490` + `#11816` | **Program status (OSC 7501).** Startup dialogs (project trust, first-time setup, missing session folder) report blocked status with `kind=permission`; extension dialogs take a `blockedKind`; closing one overlay keeps other questions blocked. Tack emits no OSC 7501. | M |
| Medium — notices | the `1.6.1` notices split + reasoning-drop diagnostics | **One setting per transcript notice** (`notices.cacheMisses`, `.cacheWarming`, `.compactionCosts`, `.reasoningDrops`) with `showCacheMissNotices` migrated to all four, plus OpenAI reasoning-drop diagnostics with reasons (`prefix_mismatch`, `organization_mismatch`) shown only when more items are dropped than in the previous response. Tack has only `showCacheMissNotices`. | M |
| Medium — models | `fb0fe8235` (v1.7.0 data) + `#11773` + `9627ebab8` | **Catalog refresh plus the host migrations the data needs.** GPT-6.2 Astra/Sol and their defaults, Claude Opus 5.5/Fable 5.2, Gemini 4 thinking maps, GLM 5.3, MiniMax-M3, Kimi K2.7/K3.1, `deepseek-v4.1`, retired models (gpt-5-chat-latest, Groq llama, devstral/pixtral, Together), Qwen Token Plan per-plan keys and new gateways, Ant Ling from models.dev with `thinkingFormat: "ant-ling"` as a deprecated alias, Google `supportsStrictMode`, `promptCacheKeyMode`, image-input metadata. | M–L |
| Medium — sessions | `#11975` (`1.5.2`) | **Fork a session whose folder is gone** (`Continue`/`Fork`/`Cancel`) and stop `/import` leaving duplicate copies. Verify Tack's current missing-cwd prompt before porting. | M |
| Medium — credentials/CLI | `1.5.1` | **Shell credential commands**: `tack auth login <provider>` / `auth logout <provider>` with API-key and no-browser options, without starting a session; Radius login also configures its MCP server. | S–M |
| Later — TUI | `#8158` + `#12324` | **Mermaid upgrade**: pie charts, author styles, clickable labels, diagrams in branch/compaction summaries, width notice. Tack already renders Mermaid in `tack-tui`. | M |
| Later — packaging | `#11707` + `#11711` | Per-package update summaries for `tack ext upgrade` (old → new version, unchanged/skipped/warned) and the offline-mode message. | S |
| Deferred — images | `39bfcfca1` + `f7470d066` + `c863bdf19` + `a512c3fe2` | `pi-image`/`pi-decision` provider APIs, image-generation options, image output-token accounting. Upstream's only consumer is Code Mode; without it this needs a plain image-generation tool as its own product decision, so it is not in the backlog. | L |

### Reviewed, no changes needed

- `12273` Codex system-prompt placement: `openai_responses.rs` already sends it as the
  first `developer`/`system` message.
- `12350` / `12062` bash output when an oversized line precedes a blank line: landed
  with `9e9609216` in the 2026-11-22 batch (60 KB/219 KB plus LF/CRLF coverage).
- `#12608`/`#12609` HTML export `$` expansion: Rust `str::replace` has no
  replacement-pattern expansion; structurally immune.
- `#12154` 120k entries after compaction: Tack builds the session path iteratively.
- `#12311` quadratic model merge: Tack builds the catalog once per refresh.
- `#12190`, `#12491` and similar flakes: TypeScript test-harness issues.
- `#12295` `ctx.ui.pasteToEditor` repaint: Tack's extension UI is host-rendered;
  revisit only if the plugin ABI grows a component tree.
- `#12103` Google custom fetch and auto-continuation: Tack owns its HTTP client and
  does not import `@google/genai`.
- `1.5.0` pi-schema `BigInt`/`Undefined` coercion: TypeScript schema layer only.
- `484da3a86` telemetry removal: Tack never had install reporting (`docs/telemetry.md`
  documents its own opt-in trace file).
- `p2`/`p3`/`chord`/`durable` commits (627 of 738 non-merge): experimental paths; the
  borrow-only list further down is unchanged.

### Tenth alignment landing (unreleased)

Implemented from the two candidate tables above, with regression tests.

| Upstream commit / source | Tack landing |
| --- | --- |
| `fb0fe8235` (v1.7.0 data) + `#11773` + `9627ebab8` | Embedded catalog regenerated from the `@earendil-works/pi-ai` 1.7.0 npm data: 1662 models across 41 providers (was 1179), `meta` provider added, and the `openai-decisions` / `pi-image` / `typesafe-system-one` / `openrouter-images` API groups skipped. `default_model_for` follows upstream's `defaultModelPerProvider` table. The 13 `openai-completions` models upstream leaves without `supportsStrictMode` get an explicit `false`, keeping tack's "every completions model is explicit" invariant. |
| `#12286` + `#12332` | Copilot's 14 Responses models now declare `supportsStrictMode: true` (explicit `strict` on the wire) and its 8 Claude models `supportsStrictTools: true`, both carried by the refreshed catalog data. Catalog assertion test added. |
| `#11861` | `parse_command_args` ported to the fixed parser: quotes only open an argument, `\"`/`\'` escape the matching quote, unclosed quotes stay literal. 15 regression cases. |
| `10585` + `12452` + `#8209929fb` | `OutputSnapshot` gains `full_output_error`; the bash footer says why the full output could not be saved instead of printing an empty path; `fullOutputError` in the result details and task snapshots. Deterministic regression test (persist into a missing directory). |
| `12446` | `wl-copy` now passes an explicit `text/plain` MIME type. |
| `12438` | `request_too_large` matches only as a complete ASCII identifier (Rust's regex has no lookaround, so the boundaries consume a character; only `is_match` is used). Upstream's regression table ported. |
| `12502` + `#12376` | `StreamOptions::on_http_response`; `send_with_retry` reports every attempt (status + headers) before the body is read; `ExtNotifyProvider` emits `after_provider_response` once per attempt with `status`/`headers` (the old end-of-stream payload is gone). Attempt-order server test plus an ext-level payload test. |
| `#9442` | `compat.promptCacheKeyMode` (`auto`/`enabled`/`disabled`) in both OpenAI adapters, including Azure. |
| `#12321` | Google strict tool sampling: `compat.supportsStrictMode` overrides the Gemini-version detection, Gemini 3+ (prefixed ids included) gets strict schemas and `functionCallingConfig.mode = "VALIDATED"`. |
| `12269` + `12361` + `12437` + `a588a7bc4` | `compat.supportsMidConvoEffort` for Responses/Codex: level changes travel as `configuration_update` items, the reply records `providerThinkingLevel`, Codex pins the transcript's first effort and the public APIs keep `medium`. Tests cover both baselines. |
| `ede8bdca0` + `#12418` | Copilot `reasoning_opaque` is captured in the completions stream and replayed next to `reasoning_text`; `reasoning_details` win when both arrive. SSE fixture tests cover storage, replay and precedence. |
| `356d346e4` | MCP `protocol` in `mcp.json`: `auto` keeps `initialize` and retries `server/discover` only on a rejected handshake; `2026-07-28` is stateless-only; legacy SSE stays on `initialize`. rmcp 3.9 supplies the lifecycle (`ClientLifecycleMode`), so this is wiring plus config. **Superseded:** upstream reverted `356d346e4` ("not meant to ship") and re-landed a reworked version (`981a5ee96`); the differences are closed by the eleventh landing below. |
| `#12206` + `#12434` | Retry table: Cloudflare 525 and "request rate increased too quickly". |

**Not covered by this landing:** the Anthropic-side mid-conversation features
(`supportsMidConvoEffort` per-message `output_config`, mid-conversation system
messages, `tool_addition`/`tool_removal` blocks and their betas). Copilot
Claude models carry those catalog flags, but tack ignores them until that
project lands, so their cache is still dropped on a level or tool change.
Also open: prompt cache warming / `promptCache` lifetimes, `pi-image` /
`pi-decision`, and an end-to-end check of MCP servers that echo numeric request
ids as strings (rmcp matches those itself).

### Eleventh alignment landing (unreleased)

| Upstream commit / source | Tack landing |
| --- | --- |
| `981a5ee96` (reworked stateless MCP) + `d9ebb4125` (revert) | The `auto` lifecycle now retries `server/discover` on any *initialize rejection* — any JSON-RPC error, or a 4xx answer (401/403, 5xx, timeouts and socket failures are not retried) — matching upstream's `initializeRejection`. The retry is bounded to 10 s and, when it fails too, the report names both causes. A Streamable-HTTP fixture covers JSON-RPC-error, plain-text-4xx and plain-500 answers, asserting the request order (`initialize` → `server/discover` → `tools/list`) and that a 500 is not retried. rmcp 3.9 already implements the revision's surface (`input_required` rounds, `Mcp-*` headers with `x-mcp-header` validation, `logLevel`, `subscriptions/listen`, discover-as-ping), so no protocol code is duplicated. Upstream's `57310f8ce` (extension result hooks for the files extension) does not apply to tack. |
| `d87e3273f` | GNU screen drops 24-bit color unless its `truecolor` option is on, which an inherited `COLORTERM` cannot tell: `true_color` now falls back to 256 colors when `TERM` starts with `screen`, except the `screen-*-direct` build. |
| `be2744d95` + `12548` (Kitty clear) | A destructive full redraw (`2J`/`3J`, e.g. a window resize) now drops the Kitty upload cache, so the next frame re-transmits the pixel data instead of repeating a placement whose image ED3 already dropped. Non-destructive re-anchoring still uses the cheap delete + placement. |
| `27157503e` | The follow-up key confirms an open autocomplete first: a command-name completion is applied and queued (trimmed), a path/plugin completion is only inserted and the key is consumed. Covered by a TUI test that also exercises the second press. |

### Consolidated backlog

Everything still open from both triages, Code Mode excluded. Sizes use the
S/M/L/XL scale; the order is the recommended delivery order.

1. **Small correctness batch — landed**, including Kitty clear/upload-cache and
   follow-up autocomplete (eleventh landing). Still open: MCP string request ids
   verification, Kitty id range on Konsole, and the WSL/Ctrl+Break/Git Bash
   trio.
2. **Provider cache batch — Responses/Codex landed** (`configuration_update`,
   effort pinning, Copilot strict semantics and `reasoning_opaque`); still open:
   Copilot Claude cache preservation (needs the Anthropic mid-conversation
   project), per-notice settings and reasoning-drop diagnostics.
3. **Catalog and protocol migrations — landed** (v1.7.0 data plus the
   `meta` provider and provider defaults).
4. **MCP `2026-07-28` stateless revision — landed and re-aligned** with the
   reworked upstream commit (`protocol` config; `auto` retries on any
   initialize rejection, bounded to 10 s, fixture-tested).
5. **Prompt cache warming (L)**, then **Anthropic message threads (L)**.
6. **Terminal integration (M each).** Program Resume (OSC 7577) and Program
   Status (OSC 7501) with extension `blockedKind`.
7. **Context-edit follow-ups (L).** Automatic recovery omissions and actionable
   turn/agent-settle boundary drafts, still open from batches seven and nine.
8. **Deferred MCP and `tool_search` refinements (M).** Exact/full-name ranking,
   Unicode normalization, searchable properties behind local `$ref`s.
9. **Polish (S–M).** Fork when the folder is gone, shell `auth login`/`logout`,
   update summaries, Mermaid upgrade.
10. **Borrow-design only (L, product-dependent).** p2 command menu/projects/
    artifacts, chord resumable watch, durable parked waits.

### Tracking hygiene

- `Aligned-to commit` still reads `10d1ad621` although nine landed batches have
  shipped since. It should advance to this review target once backlog items 1–3
  are landed or explicitly dropped; otherwise the weekly delta report keeps
  re-listing the same 2,500 commits.
- The baseline table now also records `Reviewed-through commit`; pointing
  `scripts/upstream-delta.sh` at that field (it currently greps only
  `Aligned-to commit`) would keep future reports scoped to the unreviewed tail.
- The MCP `2026-07-28` row is the cheapest protocol-parity win available: rmcp
  already implements the revision, so only client wiring and config are missing.

## 2026-11-22 upstream delta triage (10d1ad621 → 9c4652688)

This is a **targeted triage, not a completed alignment batch**. The review covered
the v0.87.0–v1.6.0 changelogs, feature/fix logs, and targeted comparisons against
Tack's implementation; it did not review every commit individually. The aligned-to
baseline therefore remains `10d1ad621`. No item in this section is recorded as
landed unless it is explicitly included in a landing table.

| Item | Value |
| --- | --- |
| Review target | `9c4652688590abb836b40ebd1e4725ecf9a7c7d1` (2026-11-22; v1.6.0 plus post-release commits) |
| Delta since baseline | 1,684 commits (1,660 non-merge commits) |
| Tack reviewed at | v1.0.21, `09e887eec096a488a84108b52c49a43db8742cc1` |
| Verification level | Source/changelog comparison only; no live-provider or real-terminal verification |

Cost estimates below include focused implementation and regression tests: **S** is
a small local change, **M** crosses modules or needs platform validation, **L** is
a multi-day/cross-crate project, and **XL** should have its own design and delivery
plan.

### Sync automation blocker (fix before the next alignment batch)

`UPSTREAM_REPO=/Users/zugle/workspaces/github/pi scripts/upstream-delta.sh` was run
locally and failed with `无法解析基线 commit（得到 ''）`. Before the fix below,
the canonical English document used `Aligned-to commit`, while
`scripts/upstream-delta.sh` only grepped for `对齐到的 commit`;
`.github/workflows/upstream-delta.yml` did not override `UPSTREAM_BASE`, so its
report step had the same failure. This may explain why the alignment baseline
stopped advancing, although the workflow history was not audited as part of
this review.

The bilingual parser fix is recorded in the landed table below. Expanded report
groups and the stable-mainline versus experimental-architecture view are
implemented in the third landing table; the offline test uses real per-directory
commits rather than mocked paths.

### Immediate correctness, safety, and provider-compatibility candidates

The findings in this candidate table describe the review-time state. Their
current implementations, where landed, are recorded in the landing tables below.

| Upstream commit | Candidate | Tack finding / implementation note | Cost |
| --- | --- | --- | --- |
| `87f9a3641` + `1b2aa0ca0` | Strict final tool-call argument integrity | Streaming previews may use tolerant parsing, but malformed final JSON and Responses calls without `output_item.done` must not execute. Tack currently applies `parse_streaming_json()` to final arguments and has no `argumentsError`; preserve raw arguments for model feedback instead of executing a repaired prefix. | M |
| `f715a15c1` | Incremental streaming JSON parser | Tack's coalescer reduces parse frequency but Anthropic, OpenAI Completions/Responses, Bedrock, Mistral, and other adapters still reparse accumulated text at flush time. Build one shared incremental parser and pair it with the strict-final distinction above; do not land only the performance half. | L |
| `b82477b7b` + `7a6bd5a97` + `14b804d80` | OpenAI-compatible request compatibility | Default non-OpenAI instruction messages to `system`, omit empty `tools: []` when tools are disabled, and add `requiresNonNullAssistantContent`. Tack still emits an empty array for tool history and lacks the latter compat switch. Addresses Groq, vLLM/LiteLLM, and proxy 400s. | S–M |
| `406e719a6` + `4a6a58eb5` + `aa47cedce` | Strict/untyped and Anthropic schema handling | Fall back from strict schemas with untyped nodes; preserve root `$defs`, `definitions`, and `additionalProperties` in non-strict Anthropic schemas. Tack's `convert_tools()` currently rebuilds a narrow root and can break MCP `$ref`s or hide the extra-argument constraint. | M |
| `6fcb48670` + `441f5767c` | Summary limits and print truncation exit status | Remove fixed summary output caps so reasoning cannot consume the whole summary allowance; preserve truncated print output but warn and exit non-zero on `stopReason=length`. Tack has fixed summary budgets and currently sets print exit 1 only for `Error`. | S |
| `0a4fad548` + `d3398f826` + `73f8de80b` + `3dd803d7e` | Overflow detection and output-token clamping | Leave headroom for OpenRouter tokenizer overcount, and recognize LiteLLM, Copilot HTTP 413, and Z.AI CN overflow forms. Prevents avoidable 400s and unnecessary compaction. Tack already has summary retry and cache-disabled summaries; do not rewrite those parts. | M |
| `a00a5048d` + `25190b72c` + `4699b5b26` | Retry classification | Retry temporary in-stream provider failures, empty/partial gateway responses, and standalone socket errors while excluding permanent quota failures. Cover both the assistant classifier and initial HTTP handling; changing only one layer leaves behavior inconsistent. | M |
| `1d74741e1` + `bde882c74` + `b2cb62923` + `f10993bc7` | OAuth refresh lifecycle | Serialize refreshes across processes, persist rotated tokens even if the caller is cancelled, wait for started refreshes during shutdown, and make MCP sign-in cancellable. Tack has an in-process provider lock but no equivalent cross-process/exit lifecycle. | M–L |
| `5806068c2` + `d850edee9` + `e529a82c9` + `9ffd27cfa` | MCP OAuth storage and authorization hardening | Key credentials by server name **and URL**, support metadata URL override and RFC 9207 `iss`, retain granted scopes on step-up, and allow only HTTP(S) authorization URLs. Migrate old token entries rather than silently invalidating them. | M |

### High-value feature and architecture candidates

| Priority | Upstream commit / source | Candidate and recommended shape | Cost |
| --- | --- | --- | --- |
| High — storage compatibility | `466db0fec` | **`ContextEditEntry` plus safe context boundaries.** Implement read/projection semantics before writing: branch-relative hide/replace of model context without changing raw history, shared by compaction, branch summaries, failure recovery, and forks. Split ordinary `context` from explicit full-system `context_with_system`; Tack currently exposes full messages through its transform hook and has no context-edit projection. | L |
| High — latency and tool control | `e029c3ed0` + `30a1d1849` + `ddaa0a034` + `04b97ef00` | **Deferred MCP connection and layered tool selection.** Wait only for direct servers before the first prompt; wait for deferred servers when searched/called and restore their tools after reconnect. Add `+name`/`-name`, `*` patterns, and an upstream CLI switch for disabling MCP; ordinary `--tools` must not accidentally clear MCP tools. | L |
| High — project MCP configuration | `1387af7b4` + `91f9f3b5d` | Let project MCP entries override only `enabled`/`exposure`/`toolExposure` of a global server, and let MCP servers reuse a provider login through `auth.provider`. | M |
| Medium — cache and cost | `60ac3bcc3` + `fcc33744b` + `b271b0a52` + `caa6967b6` | Preserve prompt caches across GPT thinking-level changes and dynamic tool additions/removals. Use `configuration_update`, Anthropic inline additions, and Responses message-anchored additional tools as appropriate; history edits and tool redefinitions need explicit fallback behavior. | L |
| Medium — provider catalogs and billing | `ee409a85f` + `7c22a93d0` | Fetch OpenRouter's per-key model list, limits, and prices; distinguish provider-reported billed totals from catalog estimates. Tack already has long-context tier pricing, so do not duplicate it. | M |
| Medium — provider continuation | `a758f3ae4` + `49fe0a237` | **Anthropic Message Threads.** Send only new messages when valid, fall back to a full request after earlier context/tool changes, and clean up per-session resources. The benefit is less repeated upload/latency, not a cheaper token price. Cache warming and summaries must not touch the main thread. | L |
| Medium — protocol parity | `e473b5cd8` + `beffcde92` + `6aab551a7` + `e03dca7a3` | Add additive RPC prompt `started`/`queued`/`handled` disposition; make session replacement emit lifecycle events exactly once and subscribe before running startup handlers so JSON/RPC clients do not lose `session_start` events. | M–L |
| Medium — current models | `a37306d43` + `a3f265b1c` + `139707002` + `3e4f87265` + `1692bba63` + `fe8a6f5dc` + `86918f9ee` | Refresh the embedded catalog **together with protocol migrations**: Azure Foundry Chat Completions, Kimi Coding over OpenAI Completions, current Qwen gateways and Individual CN, Gemini 4/prefixed Gemini 3+, and Copilot reasoning metadata. A JSON-only refresh is insufficient; `providers.rs` still contains the old Azure ID, Kimi protocol/base URL, and Qwen hosts. | M–L |
| Medium — tool discovery | `ae823bc0b` + `cc44fa216` + `e033f255f` + `79006f061` + `6d3e342b2` | Improve `tool_search`: name-first ranking and multi-term queries landed with deferred MCP; remaining work covers exact/full-name ranking refinements, Unicode normalization, and searchable properties behind local `$ref`s. | M |
| Later — workbench | p2 command menu/projects; `4839e41d6`, `5a14e69c0` | Add Cmd/Ctrl+K over existing built-in/session/model/extension commands and a cwd/project sidebar with working/failed/unread/child status. Keep authorization and command availability host-owned; do not add a remote arbitrary-CLI endpoint. | M–L |
| Later — agent output | p2 artifacts; `6f1a96e1d`, `da57c1662` | Add versioned Markdown/static-HTML artifacts with list/read/write/edit/show and transcript references. Use a session sidecar or independent store, not a v4 format change. Start with sandboxed static rendering; defer HTML eval, free-form annotation, and shared plugin panes. | L |
| Later — remote UI foundation | Chord delta/sync design | Add monotonic progress revisions, `afterRevision`, a bounded operation log, transcript windows, and snapshot reset/gap recovery to the existing CBOR protocol. Borrow resumable watch semantics; do not replace the protocol with Chord or claim multi-writer CRDT behavior. | L |
| Later — durable waits | `473515f9c`; `packages/durable` | Prototype one explicit parked tool (webhook or human approval) with a typed signal inbox, persisted checkpoint/deadline, timeout/cancel/duplicate handling, and restart recovery. Do not attempt to freeze arbitrary bash, Tokio futures, or running subagents, and do not promise exactly-once external side effects. | L–XL |

### Low-cost TUI and platform fixes worth batching

| Upstream commit | Candidate | Tack finding |
| --- | --- | --- |
| `9e9609216` | Preserve bash output when an over-long line is followed by a blank line | `truncate_tail()` only takes an oversized line's tail while the accumulated output is empty; a trailing blank line can therefore suppress the useful text. Also review the bash footer's `endLine` versus `startLine`. |
| `6100fe5a8` + `3bae85274` | Editor Home/End and selector PageUp/PageDown | Fullscreen currently captures these keys before the editor/autocomplete/dialogs. Use Ctrl+Home/Ctrl+End for transcript boundaries and let open menus handle selection keys first. |
| `a635f390` | Stable `/resume` selection across refresh/rename/delete | Tack rebuilds its select list and resets filtering selection; preserve identity by path and define deletion fallback rather than porting upstream's progressive-loading machinery. |
| `be2744d95` | Keep Kitty images valid after full redraw | Main-screen ED2/ED3 can invalidate an image while the upload cache later emits only its placement. Invalidate/retransmit on clear or avoid the destructive clear. |
| `672000c80c` + `4622edb79` + `4464442f9` + `1c8cb1781` | Draw fullscreen images last and crop images anchored above the viewport | Separate text clearing/output from image placement, then add bounded image-height metadata/search for cropped placements. Validate on Kitty/WezTerm/Orca rather than treating this as a single-terminal fix. |
| `e4f50d76d` + `3107a58d2` | Handle external SIGTSTP through the Ctrl+Z terminal-restore path | Include terminal-ownership follow-up semantics: no listener before start, remove only after terminal restoration, and do not interfere with an external editor. |
| `31b407dc6` | Windows console-close shutdown cleanup | Route close/SIGHUP through the same bounded shutdown as normal exit. The existing Job Object handles many child processes but does not replace extension/OAuth cleanup. |
| `b7bb7ca90` | Remaining fullscreen scroll optimization | Tack already materializes a visible window and bounds caches. Only optimize the remaining full-item offsets/spans scans (view-only frames, reuse, binary search); do not port upstream's readonly-render-array breaking API. |

### Reviewed with no immediate duplicate work

- `4438c58ba` (answer every tool call after an aborted batch): Tack already writes
  `"Operation aborted"` results for unstarted calls in sequential and parallel paths.
  An optional small follow-up is to check cancellation before lookup/hooks.
- `3a7bb6f48` (streaming read): already covered by the bounded `BufReader` line-window
  implementation.
- `cb1205e46` (very many entries after compaction): Tack builds its session path
  iteratively and is not exposed to the JavaScript spread/call-stack failure.
- `51ba3ab5b` (retry abort-listener buildup): Rust cancellation tokens/futures do not
  have the Node listener-retention mechanism.
- `5b5be2c3` (very large self-rendered tool result): the upstream crash is a V8
  spread-argument limit; Tack uses Rust iteration/extend. Large-render performance is
  a separate concern, not the same crash fix.

### Explicitly deferred / do not port wholesale

- **p2:** its README calls it an experimental prototype that "will be gone soon".
  Borrow command-menu, project/sidebar, workflow, and artifact ideas only.
- **p3:** currently a headless skeleton, not a complete successor product. Tack
  already has richer process/WASM plugin carriers; dogfood new host capabilities
  incrementally instead of rewriting the core as plugins.
- **Chord / Durable:** no wholesale migration. Borrow resumable watches and explicit
  parked waits respectively.
- **Code Mode:** not developed (owner decision, 2026-11-28). Do not revive the
  unmerged `6c330d3` experiment, "durable Code Mode replay", or upstream's
  `models.classify()`/`models.generateImages()` surface without a non-scripting
  consumer.
- **Radius/cloud backup, generic rooms/CRDT collaboration, and remote execution
  environments:** no current alignment commitment. Existing `tack serve` remains the
  remote-session path.
- **pi-schema:** primarily solves TypeScript/CSP/TypeBox concerns; it is not an
  independent Tack product feature.
- **Agent-authored self-applied production plugins:** do not bypass Tack's install
  policy, review, and WASM capability boundaries.

### Compatibility constraints for implementation

1. **Context edits:** add v3 and v4 interoperability fixtures before writing new
   entries. Preserving an unknown entry as custom data is not enough if its context
   projection is ignored. Cover migration, fork, compaction, summaries, and usage.
2. **OAuth stores:** name → name+URL key changes need backward-compatible migration,
   cross-process read/modify/write protection, and symlink-resolved lock identity.
3. **RPC:** optional response fields such as disposition are additive; lifecycle event
   ordering is not. Add golden traces for startup/new/switch/fork/clone/reload and
   JSON print, including exactly-once subscription and handler-emitted events.
4. **Threads/cache preservation:** compaction, context edits, system/tool changes,
   summaries, and cache warming need full-request or non-continuation fallbacks plus
   session-resource cleanup.
5. **Code Mode (withdrawn 2026-11-28):** nested calls would have to share the
   top-level security/permission path, and program-only structured results would
   stay off the persisted wire until a versioned schema existed. No work is
   planned; keep this note only in case the decision is revisited.
6. **Projects/artifacts:** use additive protocol metadata and sidecar stores. Do not
   change session v4 for UI-owned grouping, read state, or artifact versions.

### Recommended delivery order

1. Repair delta automation and add parser/grouping tests.
2. Land final-argument integrity, OpenAI/schema compatibility, summary/print fixes,
   and the low-cost TUI batch as focused PRs.
3. Harden OAuth/MCP lifecycle and shutdown behavior.
4. Deliver the shared incremental JSON parser as its own performance project.
5. Add ContextEdit read compatibility, deferred MCP startup, and provider/catalog
   migrations with interoperability tests.
6. Land the 2026-11-28 batch (small correctness, provider cache, catalog, MCP
   `2026-07-28`), then prompt cache warming and Anthropic message threads.
7. If the browser workbench is a product priority, add command menu/project sidebar,
   resumable watch, and static versioned artifacts in that order.

Code Mode was item 6 of this list and is withdrawn by the 2026-11-28 scope
decision; the consolidated backlog lives in that section.

### First small-fix landing (Unreleased)

These low-risk items are implemented in the current working tree and covered by
focused regression tests. They are not yet in a tagged release.

| Upstream commit | Tack landing |
| --- | --- |
| Delta automation blocker | `scripts/upstream-delta.sh` accepts both `Aligned-to commit` and `对齐到的 commit`; new offline `scripts/upstream-delta.test.sh` verifies both languages and runs in the `evals-selftest` CI job. Expanded grouping is recorded in the third landing table. |
| `9e9609216` | `truncate_tail()` retains the end of an oversized line when only blank lines follow, preserves that suffix, and keeps byte/line metadata consistent; the bash footer uses the partial line's real `start_line`. Unit coverage includes 60 KB/219 KB and LF/CRLF cases, plus a real bash-tool regression test. |
| `441f5767c` | Print mode warns on stderr and exits 1 for `StopReason::Length` in both text and JSON modes while retaining partial stdout. Error behavior is unchanged. The separate `6fcb48670` summary-budget item is recorded in the second landing table below. |
| `6100fe5a8` + scoped portion of `3bae85274` | Bare Home/End reach the fullscreen editor; Ctrl+Home/Ctrl+End own transcript boundaries; open autocomplete receives PageUp/PageDown before transcript scrolling. Dialogs already had input priority. The remaining custom-selector work and upstream's `capturesViewportInput` component API are not ported. |

### Second small-fix landing (Unreleased)

These follow-up items are also implemented and covered by focused tests.

| Upstream commit | Tack landing |
| --- | --- |
| `b82477b7b` + `7a6bd5a97` + `14b804d80` | OpenAI-compatible instruction messages default to `system` outside OpenAI's own API; empty `tools: []` is omitted unless `requiresToolsWithToolHistory` opts in; `requiresNonNullAssistantContent` independently selects `""` for tool-call-only assistant replay. Explicit `supportsDeveloperRole` still overrides detection. Request-level tests cover OpenAI/Groq/OpenRouter roles, vLLM-style empty tools, both opt-ins, and null versus empty-string assistant content. |
| Scoped portion of `a635f390` | `/resume` refresh preserves the selected session path across rename and sort changes. Delete falls back to the next row, then the previous row at the end. Tack has synchronous rather than progressive loading, so upstream's pending-partial-list machinery is unnecessary. Tests use real named session files. |
| `6fcb48670` | Compaction history, split-turn prefix, and abandoned-branch summaries use `model.max_tokens` directly; a zero model limit omits the override. `reserveTokens` remains only the compaction trigger. Tests capture provider options and verify the model limit instead of a reserve-derived cap. **Tack policy difference:** when omitted at both ordinary and active-model levels, the reserve defaults to 10% of `contextWindow` (about 90% trigger occupancy), rather than a fixed 16,384 tokens; explicit numeric reserves retain their fixed-token semantics. |

### Third upstream correctness landing (Unreleased)

These provider-integrity, compatibility, retry, and reporting items are
implemented in the current working tree and covered by offline/focused tests.

| Upstream commit | Tack landing |
| --- | --- |
| Delta report grouping follow-up | Reports now group `packages/tui`, `mcp`, `codemode`, `chord`, `durable`, `apps/p2`, `apps/p2-mac`, and `apps/p3` explicitly. A second, non-overlapping view separates stable-mainline commits from commits touching p2/p3/Chord/Durable experimental paths; cross-directory experimental commits stay on the experimental side. Offline tests create real commits for each group and verify counts. |
| `87f9a3641` + `1b2aa0ca0` | Streaming arguments remain lenient previews, while completed Anthropic, Bedrock, Mistral, OpenAI Completions, and Responses calls use strict parsing plus string-literal repair. Empty/blank arguments become `{}`; non-objects and malformed JSON become `{}` plus optional camelCase `argumentsError` containing the cause and raw text. The agent returns that error as a ToolResult before preparation, hooks, or execution in both execution modes. Responses `response.completed` with a tool call missing `output_item.done` is now an in-band stream error. Existing length-stop rejection still takes precedence. |
| `406e719a6` + `4a6a58eb5` + `aa47cedce` | Strict conversion rejects nodes lacking `type`, `anyOf`, and `enum`; `prefer` falls back to non-strict and `require` retains the explicit error, while enum-only nodes remain supported. Non-strict Anthropic conversion preserves only the additional supported root fields `additionalProperties`, `$defs`, and `definitions`, keeping local `$ref` targets and extra-argument constraints without widening strict schemas. |
| `09f105957` + `0a4fad548` + `d3398f826` + `73f8de80b` + `3dd803d7e` | A shared `streamSimple`-style estimator uses the latest applicable assistant usage plus estimated trailing messages. Anthropic, Bedrock, Google, Mistral, OpenAI Completions, and Responses clamp the caller or model output cap with `max(4096, ceil(15% input))` headroom and the upstream 32768-output fallback near the context limit. Overflow detection adds LiteLLM pre-call wording, Z.AI CN wording, and anchored HTTP 413 forms; body-only 413 references and `4130` do not match, while Cerebras's private bodyless rule is limited to 400. |
| `a00a5048d` + `25190b72c` + `4699b5b26` | Retry patterns cover temporary provider/gateway failures, exact Anthropic `api_error`, incomplete responses, and standalone Node socket codes. Quota/billing/subscription-sharing and Z.AI 1308 exclusions run first; HTTP numeric and socket-code matching use ASCII token boundaries. `send_with_retry` now reads the error body and uses the same classifier as assistant errors, so permanent HTTP 429 quota failures are not retried but temporary provider bodies can recover. |

### Fourth OAuth and shutdown landing (Unreleased)

These lifecycle, credential-isolation, authorization-hardening, and shutdown
items are implemented with offline fixtures and process-level signal tests.

| Upstream commit | Tack landing |
| --- | --- |
| `bde882c74` + `b2cb62923` | Provider OAuth refresh is detached after the cross-process lock/recheck phase, so caller cancellation cannot drop a rotated grant. Conditional commit prevents stale writes after login/logout; graceful command exits await tracked refreshes. Regression tests cancel a live request and prove persistence, and verify that a late refresh cannot resurrect logout. |
| `1d74741e1` + `f10993bc7` | MCP refresh uses per-server process/local locks across reload → request → save, reuses grants changed by another process, refreshes rejected tokens before browser fallback, and tracks persistence during shutdown. Interactive discovery/registration/callback/manual paste is cancellable; `tack mcp login --timeout` bounds the whole flow (default 300 s). |
| `5806068c2` + `d850edee9` + `e529a82c9` + `9ffd27cfa` | `mcp-tokens.json` entries move atomically from legacy server-name keys to normalized name+URL keys without invalidating grants. `oauth.authServerMetadataUrl` replaces discovery (HTTPS except loopback); rmcp's RFC 9207 issuer validation receives callback/manual-paste `iss`; granted scopes survive refresh/step-up; authorization endpoints accept only HTTP(S). |
| `31b407dc6` | SIGHUP/SIGTERM and Windows `CTRL_CLOSE_EVENT` enter bounded TUI/print/RPC cleanup with a detached four-second backstop; terminal errors no longer skip extension cleanup. RPC bash executors and prompt pumps are cancelled and drained before teardown, preventing orphaned trees and late persistence. Unix subprocess tests verify graceful 129/143 exits, active-tree cleanup, and stdin-EOF 0; real Windows console validation remains platform follow-up. |

### Fifth incremental streaming-JSON landing (Unreleased)

The shared parser and adapter migration are implemented without changing the
session, RPC, ACP, or plugin wire formats.

| Upstream commit | Tack landing |
| --- | --- |
| `f715a15c1` | `ToolCallArgumentsStream` consumes each tool-argument delta once while retaining untouched raw text for the existing strict final parser. Owned snapshots use a copy budget to bound deep-cloning work, with forced EOF/error previews so trailing deltas cannot be stranded. Anthropic, Bedrock, Mistral, OpenAI Completions/Responses, tack-messages, and CodeBuddy now share this path; Responses authoritative replacement resets non-prefix state and emits only a missing suffix, while grammar/custom tools retain raw non-JSON input. Tests cover complete-document and per-prefix differential behavior, chunk/escape/Unicode boundaries, concurrent calls, replacement/reset, malformed final rejection, and trailing previews. A criterion bench compares legacy accumulated-prefix reparsing with incremental parsing, and the existing fuzz target exercises arbitrary UTF-8 split points plus strict finish. |

### Sixth context projection, MCP startup, and provider migration landing (Unreleased)

The storage-compatibility, startup-latency, and current-provider batch is
implemented with offline fixtures and mocked provider requests. Batch six implements
context-edit reading/projection only; the explicit write API and
`context`/`context_with_system` split land in batch seven.

| Upstream commit / source | Tack landing |
| --- | --- |
| `466db0fec` + `d0fe21308` | `context_edit` is a typed v3 entry and a payload-compatible v4 custom entry. Latest-on-branch omit/replace projection preserves raw history and message metadata, including imported string replacements for assistant/tool results. Compaction cut selection, projected token estimates, branch summaries, and all prompt surfaces consume the projection. v3→v4 migration remaps target ids and records rebuilt-tail source ids in `details.tackRetainedTailSourceIds`, preserving post-compaction edits. Tests cover latest-wins, branch-relative behavior, array-only roles, stale usage invalidation, compaction/summary input, and checkpoint migration. |
| `e029c3ed0` + `30a1d1849` + `ddaa0a034` + `04b97ef00` | Enabled MCP servers connect in the background; direct servers alone gate the first prompt for at most 10 seconds, while `tool_search` awaits deferred servers and merges their tools into a live pool shared by TUI/print/RPC/ACP. Reconnection rebuilds the proxies. `--tools`/`--exclude-tools` accept `*` patterns, pure `+name`/`-name` modifiers work across CLI and layered `defaultTools`, non-MCP allowlists preserve unnamed MCP tools as search-only, and `--no-mcp` disables configured servers. Dynamic-pool activation, bounded direct waits, CLI filtering, ACP/RPC smoke tests, and the agent-loop activation path are covered. |
| `a37306d43` + `a3f265b1c` + `139707002` + `3e4f87265` + `1692bba63` + `fe8a6f5dc` + `86918f9ee` | Azure is the provider id for Responses and Foundry Completions, with shared endpoint normalization, deployment-name payload mapping, and old-session replay compatibility. Kimi Coding uses OpenAI Completions at `/coding/v1`; four Qwen plans use the current gateways and per-plan credential fallback; Gemini 4+/prefixed ids use `thinkingLevel`; Copilot reasoning usage accepts top-level `reasoning_tokens`. The embedded 1179-model catalog updates the Azure/Kimi/Qwen/Copilot slices. A full generated catalog refresh was not possible offline because upstream's generated provider-data files are not materialized in the local clone; unrelated provider snapshots are unchanged. |

### Seventh compatibility-closeout batch (unreleased)

This batch implements a targeted Context Edit, RPC, MCP, and provider slice from
the exact upstream contracts. It is not a full review of the 1,684-commit delta,
so the formal alignment baseline does not advance.

| Upstream commit / source | Tack landing |
| --- | --- |
| `466db0fec` + `aef5fc429` | `SessionManager::append_context_edit` adds the explicit write API: active-branch and role/content validation, omit/replace, assistant/toolResult string normalization, and one v3/v4/SQLite/in-memory write path; rejection leaves the leaf and file unchanged. tack-RPC 3.1 adds `transformContextWithSystem`: ordinary handlers transform the non-system projection before full handlers authoritatively transform the complete transcript, with no fallback resurrection of final prompt/tools. Rust, TypeScript, and Python SDKs are wired. **Not wired:** automatic recovery omissions and actionable turn-boundary drafts. JSON-RPC uses structural equality to approximate JS reference identity. |
| `e473b5cd8` + the RPC portion of `beffcde92` | prompt/steer/follow_up return additive `data.disposition`; extension commands and blocked UserPromptSubmit inputs are `handled`, and the `started` response precedes `agent_start`. new/switch/fork/clone cancel and drain the old run, emit one `sessionShutdown`/`sessionStart` pair each, then return success. Lifecycle names were also fixed to the protocol's existing camelCase forms and now carry a reason. **Not covered:** JSON print entry-event golden traces, `6aab551a7`, or empty-bind reload (`e03dca7a3`); Tack has no equivalent complete extension runtime/reload surface yet. |
| `1387af7b4` + `91f9f3b5d` + `4d72d05bc` | Session loading and `tack mcp list` share raw JSON merging: a project entry without command/url/type may shallow-override only enabled/exposure/toolExposure, toolExposure is replaced wholesale, and invalid entries preserve the global definition. A full project definition with auth is rejected; one without auth does not inherit secrets. Global/extension Streamable HTTP `auth.provider` resolves the derived API key through the provider auth resolver on every POST/GET/DELETE, overrides static Authorization, and never enters MCP OAuth. HTTPS/loopback and source restrictions plus provider login/logout guidance are included. A local long-connection test verifies tok1→tok2. |
| `bbb61e34a` + `6671c6047` + `561a2e066` | OpenRouter default affinity, Baseten catalog opt-in, existing Fireworks/Cloudflare flags, and OpenCode/OpenCode Go headers are wired. `cacheRetention=none` disables generic affinity but not OpenCode. Explicit request headers win case-insensitively across the applicable Chat Completions, Anthropic, Responses, and Google paths. |
| `16235fd93` | Google/Vertex clamps requested and disabled thinking through `thinkingLevelMap`, searching upward before downward, preserves native medium, normalizes mapping case, and rejects invalid mappings instead of hard-coding MINIMAL/HIGH. |
| `1e39862f6` | llama.cpp queries `/props?model=<id>&autoload=false` only for loaded models, avoiding wake/autoload side effects on sleeping/unloaded entries. An `enable_thinking` template produces the exact reasoning map and `qwen-chat-template` compat. |
| `46bde88a1` | `compaction.modelOverrides` overrides reserveTokens/keepRecentTokens independently for an exact provider/modelId across manual, threshold, overflow, and `/context` paths, while retaining `6fcb48670`'s model-output-limit semantics. **Difference:** malformed values retain Tack's existing tolerant-settings fallback; upstream's per-field error validation is not separately implemented. |

### Eighth session-entry event streaming landing (unreleased)

This batch adds the host/API prerequisite for the upstream lifecycle regressions
and verifies real client-visible ordering with the demo extension. It still does
not implement the complete extension command/runtime reload surface.

| Upstream commit / source | Tack landing |
| --- | --- |
| `6aab551a7` (startup portion) + `beffcde92` | tack-RPC 3.2 adds `session/appendEntry` to the Rust, TypeScript, and Python SDKs. TUI, print, and RPC persist the custom entry; JSON print emits its session header before startup handlers and then `entry_appended` before `agent_start`. RPC startup and new/fork/clone/switch traces prove each handler-appended entry arrives exactly once before the command success response. Session lifecycle completion requests await handler side effects (with a v3.1 notification fallback), direct awaited writes close the response/event queue race, and lifecycle callbacks run without the session state lock. |

**Not covered:** print replacement driven by an extension `/renew`/
`ctx.newSession()` command and empty-bind reload (`e03dca7a3`). Those require the
complete extension command context and reload/resource-rebuild surface; emitting
a duplicate `sessionStart` without rebuilding extensions would not be equivalent.

### Ninth recovery and small-compatibility landing (unreleased)

This batch moves session persistence ahead of `message_end`, wires overflow
recovery to durable source ids, and closes the independent settings/completion
gaps. It does not claim the full actionable-boundary project.

| Upstream commit / source | Tack landing |
| --- | --- |
| `466db0fec` + `02726086d` | `SessionHooks`/RPC/ACP/remote finalization persists messages before publishing `message_end` and returns source entry ids. `tack_session::omit_recovery_attempt` resolves the assistant by source id (including replacements and retained-tail provenance), validates all targets, and omits matching tool results before compaction while preserving raw history. Agent-loop tests pin finalize → omit → compact order; length-truncated tool calls instead synthesize failures and continue without omission. v3/v4 reopen, replacement, duplicate-message, unrelated-result, and missing-provenance tests are included. **Not covered:** provider-internal transient retry attempts (not persisted today), the upstream pre-prompt recovery driver, or actionable turn/agent-settle boundary drafts. |
| `46bde88a1` | Ordinary and exact-model compaction token settings now use lazy per-field validation: non-negative safe integers only, ordinary fields validated first, malformed active override entries rejected, and unrelated models/fields untouched. Errors propagate through TUI, print, RPC, ACP, and remote instead of falling back silently. |
| `d7951ec36` + `36af9dc48` | Slash autocomplete ports the upstream fuzzy scorer and final two-stage skill behavior: bare-name matches rank first, full-name-only skill matches follow, preserving `/skill` listing and `/skbra` shorthand. Tests cover research-idea vs deep-research, ordinary commands/templates, explicit skill queries, and stable prefix ordering. |

## 2026-09-21 alignment batch (baseline 4a6ed0194 → 10d1ad621)

160 upstream commits reviewed one by one (report generated by
`scripts/upstream-delta.sh`).

### Landed

| Upstream commit | Content | Tack landing |
| --- | --- | --- |
| `890f92088` + `af7359b90` | Unknown providers default to non-strict tools; Cerebras excluded | `0741270`: `compat.rs` default changed to false; catalog.json gained explicit `supportsStrictMode` for 593 openai-completions models (508 missing ones written per upstream whitelist rules); with unit tests + catalog integration test |
| `e5d18382a` + `e98f287ee` + `c37b0e03b` | Retry Cloudflare 520 / Azure peak errors; backoff capped at 60s | `ba52cba`: two RETRYABLE_PATTERNS entries + `retry_delay_ms` (`RetryPolicy.max_agent_delay_ms`, `settings.retry` gains `maxAgentDelayMs`) |
| `4bd3f48df` | GLM-5.2 uses `reasoning_effort` on Mistral | `c33d2c0`: `uses_reasoning_effort` gains a `zai-glm-5-2` branch |
| `1283afd0d` | Thinking replay for Anthropic's renamed models | `8cfd6ea`: message_start no longer overwrites `output.model`; differing names recorded as `response_model`; fallback pricing not ported (Tack has no server-side fallback) |
| `8a7b0c03d` | Bedrock 1h cache-write billing | `ae0d0fe`: metadata `cacheDetails` accumulated into `cache_write_1h` when `ttl=="1h"` (the pricing side was already ready) |
| `0c7bb7c5c` | Responses errors carry the provider name | `bfef4a8` |
| `8bdcd4498` | Compaction cut point for oversized trailing tool results | `c198896`: `find_cut_point` falls back to the last cut point when none is found |
| `acaa253cc` | Extension tool parameter schema validation | `e8d38a5`: `ToolSpec::validate_parameters()` + filtering malformed tools after the handshake |
| `b6419322e` | Templates with bad frontmatter no longer silently dropped | `875a3b4`: `tracing::warn!` (the ResourceDiagnostic system not ported) |
| `59eb4c393` | Copy shortcut description | `d588e4b`: Chinese and English copy |
| `9b791a4cc` | Exact session id without a full scan | `8189909`: `--session-id` switched to header-only `find_session_by_id` |
| `3349e1db1` + `60e7e76bd` + `6dff740fa` | Clipboard trio | `127f25e` + `6c67877`: new `tack-tui/src/clipboard.rs` (native backend dispatch pbcopy/wl-copy/xclip/xsel/termux/PowerShell, descriptive errors on failure, OSC 52 only as a fallback for remote/no-display, WSL prefers the Windows clipboard); tack-app call sites surface failures as notices |
| `661619e87` + `0e283203c` (attached to overflow.ts as a whole) | overflow detection + compact-and-retry | `ac119b5` + `c7e1af5`: new `tack-ai/src/overflow.rs` (three detectors: error pattern / silent over-window / length-stop, plus `is_recoverable_length`); agent-loop overflow recovery — new `AgentHooks::compact_for_overflow`, implemented in three places: `SessionHooks`/`RpcCompactionHooks`/`HostCompactionHooks` (each extracting a `run_compaction` core), budget mirroring `_overflowRecoveryAttempted` (reset on new user message / successful response) |
| `0e283203c` remainder | length-stop recovery wiring | `a53d3c4`: agent-loop Length branch — `is_recoverable_length` (output below the requested expected cap is judged as context pressure / server-side truncation; the expected cap takes the caller's `max_tokens` override over the model default; a user-configured small cap counts as genuinely hitting the cap and is not compacted) goes through compact-and-retry on hit (sharing the overflow recovery budget); a second length stop or genuinely hitting the cap goes through the existing fail-truncated-tool-calls path; with four tests |
| `bfa686240` | CJK punctuation file completion | `a03b825`: CJK punctuation (U+3001–303F + upstream's explicit fullwidth list) as token separators, the same judgment synchronized in three places: `compute()`, `refresh_autocomplete` performance gating, `ext_trigger_token` (plugin triggers); CJK characters remain word characters |

### Reviewed, no changes needed

| Upstream commit | Conclusion |
| --- | --- |
| `a8b3dd199` signal kills shell | `tack-tools/bash.rs` already has equivalent semantics and tests |
| `de2de549b` compaction cancel race | covered by architecture (lineage validation + dual stale guards + tokio cancellation semantics) |
| `dd01f5b24` recent session discovery | already pure stat sorting, lighter than post-fix upstream |
| `e86102f18` Codex Off effort | current behavior already matches post-fix upstream |
| `9e05370b2` mid-session system message | collapsed replay equals upstream's default behavior; provider-native pass-through (cache optimization) is an independent enhancement |
| `47a18e37b` GIF magic bytes | Tack identifies images solely by extension, structurally immune |
| `590144609` fuzzy delay | no per-character regex scoring, structurally immune |
| `faa9863cb` queue message input hook | tack-ext has no input interception event, structurally immune |
| `509ee2bd0` user bash hook fail-closed | no extension routing attack surface |
| `46c9de402` event de-registration | static subscription model, no snapshot-iteration issue |
| `465853498` + `13784598d` thinking drop notices | Tack has no such notice feature surface |
| `fe219d7f8` bash duration format | Tack does not display durations |
| `fde6d778f` summary click-to-collapse | Tack summaries always render in full, no corresponding interaction surface |
| `b03a367a4` Anthropic fallback config | Tack has no server-side fallback, nothing configurable |
| `e4c75a732` + `16292398a` forced system prompt | upstream net diff is zero (revert); Tack never had this predecessor design |
| `21b8cc1a4` stale image conversion | converted synchronously at render time, no async cache race |
| `b7f788194` remote prompt event | Tack remote client has no one-shot prompt-then-exit path |
| `60740991c` Node module cache, `40c256ccc` jiti lazy loading | TS/Node-specific |
| bug reporting group (`3c75b2747`/`d1230ea20`/`d875512cc`/`c7cdb460a`/`1e0fe2049`/`63787ee6b`) | feature does not exist at all, deferred; needs re-evaluation when introduced |
| `7e1950768` experimental micro agent | not a mainline alignment item |
| `bdee230f1` image generation model catalog | Tack has no image generation feature |
| `fa0e1f48a` LaTeX | Tack has no LaTeX rendering |
| `d92eb8d4b` Fireworks deferred tool loading | Tack fireworks goes through openai-completions; the runtime already supports tool_references, the catalog follows on next refresh |
| `3390bd936` cache warming late guard | attached to the warming feature (not ported); must be included when it is ported |

### Tracking / TODO

- **Pico/Pico5 design doc stream (37 commits) + chord (operation log) + durable + `10d1ad621`**: under observation, following the v4 fork-policy line of "borrow the design, don't follow blindly". If Tack starts a persistent agent runtime project, re-read the final converged Pico5 docs (the pico→pico3 intermediate drafts are obsolete); chord's operation log direction is better than delta snapshots.
- **Regular model-catalog refresh**: this batch added 508 explicit `supportsStrictMode` entries; the rest waits for the next full npm refresh (deepseek/openai-codex/fireworks/google/vercel/kimi-coding, new meta/radius, anthropic `promptCache`/`inputLimits`, google thinking levels from models.dev).
- **Pending ports (by priority)**:
  1. session affinity headers (`bbb61e34a` OpenRouter default-on + `6671c6047` Baseten + `561a2e066` OpenCode headers) — compat fields + header emission, cache-hit gains. **Landed in batch seven.** **kimi-coding evaluated and excluded (2026-09-22)**: Moonshot's cache is an org-level shared prefix cache (the official docs explicitly say "shared within the same organization"), it honors no affinity headers, and there is no server-side per-replica routing problem; its real gap is top-level `cache_control` — see "Incidental fixes" `5954421`
  2. `16235fd93` Gemini thinking-off switched to thinkingLevelMap clamp (landed in batch seven)
  3. ~~`f5c946480` image input limits~~ **deferred (evaluated 2026-09-22)**: the upstream feature itself is "data first, enforcement half in place" — the only thing actually enforced is the `images.resize` profile override, and all models in the upstream catalog currently use the default profile (2000x2000/4.5MB/jpeg80), equivalent to Tack's existing fixed behavior; `maxPerMessage`/`maxPerRequest`/`maxRequestBytes` have no enforcement layer upstream either. A full port requires first adding an execution context to `AgentTool::execute` (aligning with upstream `ExtensionContext`'s model/cwd), an ABI evolution across 5 crates + the plugin protocol — a separate project. Tack's Model deserialization does not reject unknown fields, so future npm refreshes bringing in `inputLimits` data are safe. Re-evaluate after the dependency lands
  4. ~~length-stop recovery wiring~~ → landed in `a53d3c4` (see the "Landed" table)
  5. `1e39862f6` llama.cpp `/props` thinking detection (landed in batch seven)
  6. `46bde88a1` per-model compaction budget (settings `modelOverrides`; landed in batch seven, with the documented strict-validation difference)
  7. `dfbf793b7` session selector background progressive loading
  8. `b73412a37` Meta provider + Muse OAuth (independent feature)
  9. `4d38031fb` radius baseline catalog (small)
  10. `c596d09d9` + `3390bd936` prompt cache warming (medium-large, cost optimization)
  11. TUI: ~~`bfa686240` CJK punctuation file completion~~ (landed in `a03b825`), `d7951ec36` skill completion bare-name scoring, `803f0e906` WezTerm fullscreen images (verify with a real test first)
- **Independent infrastructure TODO**: `AgentTool::execute` execution context (aligning with upstream `ExtensionContext`: model/cwd etc.) — the common prerequisite for several upstream features such as the image resize profile and read's ctx.cwd; spans tack-agent-core/tack-tools/tack-ext/tack-ext-wasm/tack-app and requires the plugin protocol to evolve alongside
- **evals borrowings**: `42cd371ba` TUI footer eval idea (verify docs are actually injected into the model context), `f3564a1d4` docs-navigation reachability static check — can be ported into evals/docs-audit at low cost.

### Incidental fixes (non-upstream items)

- `5954421`: **kimi-coding prompt caching fix (ahead of upstream)**. The
  Moonshot Messages API only honors `cache_control` at the request **top
  level** (markers inside message bodies are ignored; by default it only reads
  the 5m cache and never writes). Both Tack and upstream TS previously only
  marked inside message bodies → kimi cache writes were completely ineffective
  and the cacheRead discount was lost. Fix: when
  `AnthropicCompat.top_level_cache_control` is enabled, send `cache_control`
  at the top level (Short→5m / Long→`ttl:1h`, reusing the CacheRetention
  mapping) and no longer mark inside message bodies; the 4 catalog kimi-coding
  models are flagged. Verification: run two sessions back to back and watch
  the response `usage.cache_read_input_tokens` turn non-zero. **Follow-up
  (2026-10, Moonshot billing split)**: Moonshot's context-caching upgrade
  bills Cache Write separately (5m write = input price, 1h = 2×, hits =
  1/10). First-party k3 models (`kimi-coding`/`moonshotai`/`moonshotai-cn`)
  gained `cacheWrite` = input price in the catalog (was 0), and the
  top-level Short marker now pins an explicit `"ttl":"5m"` — Moonshot's
  Messages contract only documents ttl-bearing markers.
- `4635473`: three extension_tests demo-plugin tests share the
  `TACK_AGENT_DIR` environment variable and interfere with each other in
  parallel (a pre-existing flake, reproducible at baseline); serialized with
  ENV_LOCK.

## 2026-09-08 alignment batch (baseline → 4a6ed0194)

### Landed

| Upstream commit | Content | Tack landing |
| --- | --- | --- |
| `96617628e` | all mistral-medium-* use `reasoning_effort` (prefix match) | `tack-ai/src/api/mistral_conversations.rs` `uses_reasoning_effort` changed to `starts_with("mistral-medium-")`, with a prefix-match unit test |
| `fcff255b0` | built-in tools default `{ type: "json_schema", strict: "prefer" }` | `tack-agent-core::AgentTool` gains a `constrained_sampling()` default method; read/bash/edit/write return prefer; tests in `tack-tools` |
| `7d8ab31a4` | Copilot `gpt-*` prefix always routes to the Responses API | github-copilot in `tack-ai/catalog.json` refreshed from npm 0.85.1 data (10 → 28 models), with new routing rules overlaid (`gpt-6-astra` rerouted from completions to responses; rules: `gpt-`/`grok-`/`oswe`/`mai-` → `openai-responses`) |
| `e687434a6` + `47acd8e6c` | tree navigation concurrency guard: rejected during streaming/compaction; re-checked after the dialog closes | RPC: new `RpcState.is_compacting` field, `fork` command checks `is_streaming`/`is_compacting`; set for the whole compaction (including error paths); TUI: `/fork`, `/tree`, `/rewind` check `running` on open, re-check on fork confirmation; with RPC tests |
| `ab9e6f89b` | Alt+scroll wheel ×5 acceleration (SGR button bit 3 = Alt) | `tack-tui/terminal.rs` restores the dropped crossterm mouse modifiers mapping; `scroll_view.rs` scrolls 3→15 lines with Alt |
| `caf6dfe73` | clipboard operations moved off the UI thread | `tack-app/tui/input.rs` Ctrl+V image/text clipboard reads wrapped in `spawn_blocking` (both the arboard and CLI paths) |

### Reviewed, no changes needed

| Upstream commit | Content | Conclusion |
| --- | --- | --- |
| `b2602be77` | EventStream queue `shift()` O(n²) fix | tokio channels on the Rust side have no such issue; existing `remove(0)` call sites are all bounded small queues |
| `9841914c7` | mouse hover does not change list selection | Tack `terminal.rs` directly drops `MouseEventKind::Moved`; hover never reaches the component layer, structurally immune |
| v4 fork-policy (`6dfc66d32`, `85186f823`, `41218b394`, etc.) | retain namespace projection, lane state reset | belongs to agent harness storage v4 (lanes/named branches); Tack's session format is still v3; v3 `forkFrom` semantics (copy all non-header entries + parentSession pointer) verified item by item to match `fork_from_in`/`sqlite_backend::fork_session` |

### Patterns adopted by reference

- **Backend conformance test suite** (the pattern of
  `packages/agent/.../testing/conformance/session-repo.ts`): added
  `tack-session/tests/backend_conformance.rs`, running the same scenarios
  against both the JSONL and SQLite backends and comparing structural
  fingerprints (ids stripped, parentId normalized to positional indexes,
  nested timestamps recursively erased). Covers append/reopen, branch+path,
  fork isolation, invalid-id rejection; 4 cases.
  The TS side's WP08 batch also plans to bring the SQLite backend under the
  same contract — Tack covered it first.

### Tracking / TODO

- [x] **Storage v4 migration** (landed 2026-09, including write-path closure):
  `tack_session::v4` + `v4_bridge` modules, `fork_policy` (see
  `crates/tack-session/V4_NOTES.md` for details) — transaction log format
  (header/write type fields aligned field-by-field with upstream codec/types),
  two-pass streaming legacy v3→v4 migration (original file kept as .bak,
  encryption stays encrypted), fork-policy namespace projection rules ported
  item by item (`tack.lane.state` reset, `tack.result`/`tack.op.*`/
  `tack.pending.*` dropped, unknown `tack.*` preserved namespaces raise an
  error). **`SessionBackend::JsonlV4` is the default backend**: new sessions
  write v4 natively, opening v3/v2/v1 files migrates transparently,
  `sessionBackend: "v3"` is the escape hatch. Write-path mapping: one
  transaction per entry (entry + tip + mirror values + usage ledger row); v3
  mutation entries (model_change/thinking/session_info/label) are stored as
  custom entries mirroring current values. Deliberate trade-offs: migration
  entry ids use 8-char uuid-v4 (not uuidv7); migrate immediately on open
  (upstream defers to the first commit); unknown/future entry types are
  preserved as custom entries instead of upstream's error (Tack's no-data-loss
  principle); corrupt lines without ids are skipped.
  **Remaining**: WP07 (SQLite v4 backend, repo-level session list) and the
  operation/pending runtime are not implemented; forks start from in-memory
  current state (WP08 two-pass streaming scan not done).
- [ ] **Regular model-catalog refresh**: `catalog.json` is a manually
  converted snapshot (1130+ models after this Copilot refresh). Recommend
  checking for new npm `@earendil-works/pi-ai` versions and doing a full
  refresh at each alignment, rather than only patching a single provider.
- [x] **Docs evals** (`9211da172`) (landed 2026-09): `evals/docs-audit/` —
  `static_check.sh` model-free cross-validation (settings keys / hook events /
  CLI flags / features.* keys vs. code) + 3 agent-driven deep audit tasks
  (deterministic anchors generate expected values; tasks automatically flip
  expectations when docs or code drift).

## Historical baselines

| Date | Upstream commit | Notes |
| --- | --- | --- |
| 2026-09-08 | `4a6ed0194` | mistral/strict sampling/Copilot catalog/navigation guard/TUI details + conformance test suite |
| 2026-09-21 | `10d1ad621` | strict default/retry/overflow recovery/clipboard/small-fix batch; Pico5 under observation |
