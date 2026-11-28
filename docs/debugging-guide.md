# Tack Debugging Guide: From Symptom to Verified Root Cause

**English | [简体中文](debugging-guide.zh-CN.md)**

This guide helps new Tack developers debug methodically. It is organized by
symptom rather than by Rust chapter: start with the section that matches what
you observe, build a minimal reproduction, and finish with deterministic
evidence.

Use it alongside the [First-PR Workshop](first-pr-workshop.md),
[Architecture](architecture.md), and [Contributing](../CONTRIBUTING.md). For
session or protocol failures, [Compatibility](compatibility.md) and the
[session v4 specification](session-v4-protocol.md) are normative.

## 0. The debugging loop

Do not start by changing code until the failure disappears. Use this loop:

1. **Preserve:** save uncommitted work and relevant logs. Redact credentials.
2. **Reproduce:** run the smallest command/test that demonstrates the problem.
3. **Isolate:** reduce package, target, input, platform and external factors.
4. **Observe:** read the first real error and inspect values/event order.
5. **Hypothesize:** state one mechanism that explains the observation.
6. **Test the hypothesis:** predict what changes if the mechanism is correct.
7. **Fix narrowly:** add a regression test, then the smallest correction.
8. **Verify:** rerun focused and broader checks; record what actually ran.

Write this sentence before a non-trivial fix:

> When ___ happens, the system should ___ even if ___, but currently it ___.

If you cannot fill in the blanks, you probably need more observation rather
than a larger patch.

### Safety rules

- Never debug by pointing migration code at the only copy of a user session.
- Never replace a deterministic mock with a live provider to make a test pass.
- Do not paste API keys, OAuth tokens, private headers or session contents into
  logs, issues or PRs.
- Do not use `git restore`/`reset --hard` on files containing wanted work.
- Do not cancel a silently wedged CI job before considering its log-preservation
  behavior; see §11.4.

---

## 1. Compiler and Cargo failures

### 1.1 Reduce the feedback scope

Start with the affected package instead of rebuilding everything:

```sh
cargo check -p tack-tools
cargo check -p tack-agent-core
```

Use the editor for navigation, but treat Cargo output as authoritative. If a
large build produces many messages, fix the **first primary error** first;
later diagnostics may be cascading effects.

### 1.2 Read the complete diagnostic

Look for:

- error code and short message;
- expected and found types;
- where a value was moved or borrowed;
- trait bounds that were not satisfied;
- imports and enabled features;
- notes about awaits, captures or generated futures.

| Diagnostic | First question | Better response |
|---|---|---|
| E0382 moved value | Who consumed it, and does the caller still need it? | Borrow, restructure ownership, or clone deliberately |
| E0502/E0506 borrow conflict | Which shared/mutable borrows overlap? | Shorten scopes or redesign access |
| E0106/E0597 lifetime | Which input owns returned/referenced data? | Return ownership or tie output to a valid input |
| E0277 trait bound | Which trait is missing: `Clone`, `Debug`, `Send`, etc.? | Derive/implement when appropriate or change the bound |
| E0308 mismatched type | What exact types are expected/found? | Convert at the boundary or change the API |
| E0599 missing method | Is the receiver/type/import/feature correct? | Import the trait or fix the type; do not add a random method |
| Future not `Send` | What non-`Send` value lives across `.await`? | Drop guards/references before awaiting or redesign ownership |

Clippy/rustc suggestions are hypotheses, not commands. Understand why a
suggestion preserves semantics before applying it. Do not respond to ownership
errors with blanket `.clone()`, `'static`, `Arc`, `unsafe`, or lint allowances.

### 1.3 Method exists but the compiler cannot find it

Check:

1. receiver type (`String` versus `&str`, reference versus value);
2. module visibility (`pub`, `pub(crate)`, private);
3. whether the trait providing the method is in scope;
4. whether the item is behind a Cargo feature or `cfg`;
5. whether you selected the package/version you think you did.

Use precise navigation:

```sh
rg -n "trait AgentTool|fn execute\(" crates/tack-agent-core crates/tack-tools
rg -n "pub use .*Provider|pub mod provider" crates/tack-ai/src/lib.rs
```

### 1.4 Dependency, lockfile and offline confusion

Distinguish:

- **dependency download/resolution**: initial setup may need network;
- **test behavior**: tests must not contact live providers/services;
- **`--locked`**: CI requires the committed lockfile to remain sufficient;
- **`--offline`**: usable only when required toolchain/index/crates are already
  available locally.

Do not delete `Cargo.lock`, run a broad upgrade, or `cargo clean` as the first
response to a compiler error. If dependencies or workspace versions changed
intentionally, regenerate the lockfile and review the dependency diff.

---

## 2. Test selection and test output

### 2.1 `running 0 tests` is not verification

A successful process exit with zero matching tests proves nothing about the
intended behavior. List test names and inspect the filter:

```sh
cargo test -p tack-tools --lib -- --list
cargo test -p tack-agent-core --test loop_tests -- --list
```

Filters are normally substrings:

```sh
cargo test -p tack-tools --lib no_truncation_needed
```

`--exact` requires the full test name. A unit test inside
`truncate::tests` needs its module path:

```sh
cargo test -p tack-tools --lib truncate::tests::no_truncation_needed -- --exact
```

A top-level integration test in `loop_tests.rs` has no source-module prefix:

```sh
cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use -- --exact
```

If you see zero tests, check:

- package (`-p`);
- library versus named integration target (`--lib` versus `--test`);
- substring versus exact matching;
- full module path;
- feature-gated or platform-gated tests.

Never paste a zero-test command into a PR's verification list.

### 2.2 Make test output visible

```sh
cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
RUST_BACKTRACE=1 cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
```

Use `dbg!` temporarily for values, and add useful assertion context:

```rust
assert_eq!(count_lines(input), expected, "input={input:?}");
```

On PowerShell, set `RUST_BACKTRACE` using PowerShell environment syntax rather
than copying the POSIX prefix form.

Read assertion output in this order:

1. test name and location;
2. expected/left and actual/right values;
3. custom input context;
4. first panic, not later cleanup failures;
5. whether the fixture itself is valid.

### 2.3 Failure is local but not on CI, or the reverse

Compare:

- OS and architecture;
- working directory and environment variables;
- Cargo features and selected target;
- test parallelism and shared global state;
- available external CLIs and shells;
- filesystem case sensitivity and path separators;
- temp directories and cleanup;
- timing and timeout margins.

Do not mark a test ignored merely to silence a platform difference. Either fix
the product/test contract or document and gate a genuinely platform-specific
scenario.

---

## 3. Async tests or agent runs hang

A hang is usually a missing completion condition, not a reason to increase a
timeout blindly.

### 3.1 Add a diagnostic timeout

For a potentially hanging stream, follow the pattern used in retry tests:

```rust
let message = tokio::time::timeout(
    std::time::Duration::from_secs(5),
    stream.result(),
)
.await
.expect("stream must produce a final result within five seconds");
```

If incremental events matter, consume them first with a bounded loop/test
harness, then await `result()`. A timeout converts an indefinite hang into a
named failure; it does not fix the underlying contract.

### 3.2 Inspect the producer/consumer checklist

**Producer:**

- Is every success path followed by `finish`/`end`?
- Does every error/cancel path emit a terminal event and final result?
- Can `?`, `return`, `break` or panic bypass termination?
- Does the sender remain alive unexpectedly because of a clone?
- Is the provider mock stateful enough to finish the scripted interaction?

**Consumer:**

- Is it waiting for `next()` after all senders closed?
- Is it waiting for `result()` while a producer task is stuck?
- Does it stop after a terminal event without draining required messages?
- Is a bounded channel full because nobody receives?

**`select!` loops:**

- After channel closure, is the branch disabled? Otherwise `None` can be
  selected repeatedly and spin.
- Can an optional branch use `pending()` correctly instead of completing
  immediately?
- Are losing futures safe to drop?
- Is there an explicit completion/timeout condition?

### 3.3 Do not use an infinitely repeating mock

The agent loop asks for another provider response after tool calls. A provider
that always returns the same tool call can keep the loop alive forever. Use a
stateful queue such as `ScriptedProvider`, and give exhausted scripts a clear
terminal error.

Relevant existing scenarios:

```sh
cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use
cargo test -p tack-ai --test retry_tests retrying_provider_synthesizes_terminal_event_for_silent_producer
```

### 3.4 Child processes can keep pipes alive

A direct child may exit while a descendant retains inherited stdout/stderr, so
a pipe reader never sees EOF. Conversely, killing only the direct test/process
may leave an orphan holding the pipe.

Tack's bash executor addresses this with process-tree cleanup and bounded
output draining. Do not “fix” a hang by waiting indefinitely for all readers.
Inspect process ownership, pipe closure and drain deadlines together.

---

## 4. Events are missing, duplicated, stale or out of order

### 4.1 Establish the expected sequence at the right layer

Separate:

1. provider `AssistantMessageEvent`;
2. agent `AgentEvent`;
3. frontend rendering/RPC/ACP projection;
4. persisted `AgentMessage`/session entry.

An adapter can be correct while agent coalescing is wrong, and the agent can be
correct while a frontend consumes deltas incorrectly. Use targeted searches:

```sh
rg -n "AssistantMessageEvent::(TextDelta|Done|Error)" crates/tack-ai crates/tack-agent-core
rg -n "AgentEvent::(MessageUpdate|MessageEnd|AgentEnd)" crates
```

Do not debug all four layers simultaneously without evidence.

### 4.2 Record facts, not screenshots alone

Useful observations include:

- event tags in arrival order;
- content/block/tool-call ids;
- whether each event is terminal;
- concatenated delta text;
- final accumulated message text;
- tool start/update/end matching;
- final result messages after the event channel closes.

`loop_tests.rs` has helpers such as `collect_events` and `tags` for this.
For coalescing, assert both **fewer updates** and **complete concatenated
text/final state**. Otherwise dropping events would look like an improvement.

Run:

```sh
cargo test -p tack-agent-core --test loop_tests rapid_stream_deltas_are_coalesced
cargo test -p tack-agent-core --test loop_tests pending_delta_flushes_when_provider_stalls
cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use
```

### 4.3 Common mechanisms

| Symptom | Mechanism to investigate |
|---|---|
| Text stays invisible during a provider stall | Missing timer/boundary flush |
| UI keeps rendering stale frames | Backlog of replaceable partial updates |
| Text disappears after coalescing | Delta concatenation or newest-partial logic is wrong |
| Delta arrives after `MessageEnd` | Overflow/drain ordering is wrong |
| Tool output tail is missing | Process exited while queued output was not drained |
| `result()` panics | Producer ended without its required final result |

When fixing one, add a scenario that reproduces the exact ordering rather than
only testing aggregate counts.

---

## 5. Retry and cancellation behave incorrectly

### 5.1 Keep cancellation scopes distinct

| Scope | Intended result |
|---|---|
| User/run cancellation (`options.cancel`) | End the run with `StopReason::Aborted` |
| Retry-only cancellation (`retry_cancel`) | Stop backoff and return the last provider error, not user abort |
| Timeout | Apply the specific tool/provider timeout policy; do not automatically relabel it as user cancellation |

A refactor that merges these tokens may compile and break all three behaviors.
Cancellation is cooperative: code must observe the token at streaming, sleep,
tool and process boundaries.

### 5.2 Inspect every backoff exit

For each retry attempt, enumerate:

- success;
- non-retryable terminal error;
- retryable error with budget remaining;
- retry budget exhausted;
- user cancel during stream;
- user cancel during sleep;
- retry-only cancel during sleep;
- inner stream dropped without a terminal event.

The final outer stream must still terminate exactly once with the correct
message. Use short/mock delays and timeouts, never real backoff minutes in a
unit test.

```sh
cargo test -p tack-ai --test retry_tests retry_cancel_ends_backoff_with_last_error
cargo test -p tack-ai --test retry_tests retry_cancel_ends_dropped_stream_backoff
cargo test -p tack-ai --test retry_tests retrying_provider_recovers
```

### 5.3 Classification bugs need neighboring cases

If `503` is retryable, also test:

- a request id containing `503`;
- `503 quota exceeded`;
- a transient transport error containing connection text;
- a quota error containing the same connection text;
- cancellation text that should not be retried.

Do not broaden a substring table until one production error passes while ten
lookalikes regress. Run classifier tests in both source and integration test
targets where applicable.

---

## 6. Provider adapter and streaming failures

### 6.1 Locate the failing layer

Use this order:

1. **Request construction:** model fields, auth, headers, tool schema, body.
2. **Transport:** HTTP status, connection, timeout, TLS/proxy (with secrets
   redacted).
3. **Wire parser:** SSE/WS event boundaries and vendor payload variants.
4. **Unified accumulator:** partial/final `AssistantMessage` and tool calls.
5. **Retry decorator:** classification, backoff, terminal synthesis.
6. **Agent/frontend:** event ordering and rendering.

A provider error visible in the TUI does not necessarily implicate the TUI.

### 6.2 Reproduce with replay, not a live account

Start with existing replay tests:

```sh
cargo test -p tack-ai --test sse_replay
cargo test -p tack-ai --test sse_replay_v2
```

When adding a fixture:

- sanitize credentials and private content;
- include realistic chunk boundaries, including boundaries inside JSON/tool
  arguments and multi-byte text;
- assert final text/tool calls/stop reason/usage as relevant;
- inspect the request body when request construction is under test;
- include malformed or incomplete terminal behavior where the contract covers
  it.

A fixture that sends the whole response in one chunk can miss the actual bug.
A live provider response is useful for diagnosis only after a deterministic
local reproduction exists, and must not become a CI dependency.

### 6.3 Environment-dependent provider behavior

Check selected model/api kind, credential source, base URL, feature/provider
registration and locally installed CLIs. Do not commit personal environment
values into fixtures. Tests that intentionally depend on external executables
should isolate/skip according to explicit project policy rather than changing
behavior for every developer machine.

---

## 7. Session parsing and migration failures

### 7.1 Protect user data first

Work on a copied fixture. Do not open the only copy with experimental migration
code, and do not delete `.bak` files to make a test scenario “clean.” Keep
encryption keys and session content out of bug reports.

Inspect only the first line of a disposable copy to identify the broad format:

- v4 header: `kind = "header"`, `v = 4`, storage layout fields;
- legacy v3 header: `type = "session"`, `version = 3`;
- older v1/v2 shapes go through the existing legacy migration chain.

Read `parse_session_header` in `tack-session/src/v4/codec.rs` instead of
guessing from the filename.

### 7.2 Match the symptom to a contract

| Symptom | What to check |
|---|---|
| Header not recognized | Exact tag/version fields and JSON validity |
| Transaction rejected | `kind`, typed write payload, `seq >= 1` |
| Final line disappears | Whether it is a newline-terminated line or an allowed torn tail |
| v3 backend rejects v4 | Selected `sessionBackend`; this is a guard against corruption |
| Encrypted entries cannot open | Correct key and encrypted-state preservation; never silently drop them |
| Migration uses large memory | Whether both streaming passes and bounded tail cache remain intact |
| Migration lost original data | Temp-file/rename failure path and preserved `.bak` |
| Unknown record changed | Whether policy requires typed preservation/custom retention/raw backup |

Useful focused tests:

```sh
cargo test -p tack-session --lib detects_v4_and_legacy_v3_headers
cargo test -p tack-session --lib rejects_seq_zero_and_malformed_writes
cargo test -p tack-session --test jsonl_proptests
```

### 7.3 Debug the reader separately from the writer

A round-trip can hide two matching bugs. Test independently:

1. parse a known fixture and inspect typed values;
2. serialize a known typed value and compare its JSON shape;
3. replay a transaction log and inspect current state;
4. migrate old input and compare the resulting context, not just file existence;
5. inject a failure before publication and verify the original remains
   recoverable.

For any format change, read the compatibility policy and add old/new fixtures.
Never assume a successful Rust `Serialize` derive proves wire compatibility.

---

## 8. Filesystem, tool and shell failures

### 8.1 Establish the working environment

Record:

- process current working directory;
- resolved absolute path (without exposing private paths publicly);
- platform path separator and filesystem case behavior;
- tool parameters after JSON/schema validation;
- permission/plan mode and sandbox policy;
- selected shell and executable resolution;
- environment variables relevant to the tool.

Use `Path`/`PathBuf` and `std::env::temp_dir()` in tests. Do not assume `/tmp`
exists on Windows or that a shell command behaves identically under Git Bash,
PowerShell and a Unix shell.

### 8.2 Output is truncated or invalid UTF-8

Distinguish bytes, Unicode scalar values and visible grapheme clusters. Tack's
output utilities enforce line/byte budgets and preserve UTF-8 boundaries. Check:

- whether the byte limit or line limit fired;
- whether the first line alone exceeded the budget;
- whether head or tail semantics apply;
- whether a trailing newline was counted as content;
- whether full output was spilled to a file while the model-visible snapshot
  was intentionally truncated.

Relevant tests:

```sh
cargo test -p tack-tools --lib tail_partial_last_line_utf8_safe
cargo test -p tack-tools --lib trailing_newline_at_byte_budget_is_not_truncated
cargo test -p tack-tools --lib overflow_spills_to_complete_temp_file
```

### 8.3 Cancellation does not stop a command

Check both cooperative cancellation and last-resort cleanup:

- Did the execution future observe `CancellationToken`?
- Was the whole process tree killed, not only the direct shell?
- Did platform job/process-group setup succeed?
- If the future was dropped, did `ChildTreeGuard` run while armed?
- Are descendants intentionally detached, in which case lifetime semantics may
  differ?
- Are output reader tasks aborted after the bounded drain?

Do not reproduce with an unbounded destructive command. Use short, controlled
sleep/output fixtures and temp directories.

---

## 9. Platform-specific and feature-specific failures

### 9.1 Local success is not platform coverage

For `cfg(unix)`, `cfg(windows)` and `cfg(not(unix))`, inspect both
implementations and their shared signature/contract. Common failures include:

- an import/type exists on only one target;
- Unix permissions or process groups copied into shared code;
- Windows job objects/process-tree behavior omitted;
- hard-coded `/tmp`, `/`, `$HOME` or shell syntax;
- temp files renamed/deleted while still open;
- tests assuming case-sensitive paths.

Run the narrowest affected tests on the real platform when possible. CI covers
Linux, Windows and macOS; state actual platform coverage in the PR.

### 9.2 Distinguish Cargo features from runtime settings

```sh
cargo check -p tack-app --no-default-features
cargo check -p tack-app --features mermaid
```

Cargo `ext`/`wasm`/`mermaid` features change compilation/dependencies. Tack's
runtime `features.*` settings change behavior and agent visibility. A bug that
appears only with a feature disabled may be an unconditional reference to an
optional dependency or an incorrect runtime fallback.

Test both relevant combinations and keep docs in sync. Do not enable a heavy
feature merely to hide a disabled-feature compile failure.

---

## 10. Memory growth and suspicious performance

### 10.1 Look for an unbounded mechanism first

- unbounded channel receiving partial-message clones;
- slow/stalled consumer with no backpressure;
- repeated full-transcript clones per delta;
- reading an entire migration/file/output into memory;
- unlimited child output or spill file;
- snapshots that serialize the full output on every poll;
- quadratic parent/path lookup or rendering.

`OutputAccumulator` and bounded agent/bash channels provide reference designs.
Queue capacity in items is not enough: also calculate maximum payload size per
item.

### 10.2 Reproduce with bounded synthetic input

Use a controlled number of deltas, entries or output bytes. Record memory/time
trends rather than claiming a problem from one slow run. Tests should assert
semantic budgets and complete output, not exact timing on a busy CI machine.

For hot-path changes, run only the matching benchmark before and after:

```sh
cargo bench -p tack-session --bench session_parse
cargo bench -p tack-protocol --bench cbor_framing
cargo bench -p tack-ai --bench streaming_json
cargo bench -p tack-tui --bench render
```

Ensure the fixture still exercises the intended typed path and the optimizer
cannot discard the work. A benchmark is not a correctness test; keep the
functional suite green.

---

## 11. Documentation, eval and CI failures

### 11.1 Formatting, lints and rustdoc

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

Apply `cargo fmt --all` when appropriate, then inspect the diff. Do not suppress
production `unwrap_used` or other lints broadly. Rustdoc intra-doc links must
refer to real items with correct visibility/path.

### 11.2 Documentation audit reports an external command flag

`evals/docs-audit/static_check.sh` scans documented long command-line options
to detect drift against Tack's CLI. Cargo, git, test-harness and external-tool
options need an explicit exclusion with a reason; genuine Tack documentation
drift must be fixed instead.

```sh
bash evals/docs-audit/static_check.sh
```

Do not add a real missing Tack flag to the exclusion list just to obtain green.
Conversely, do not rename Cargo commands merely to confuse the scanner.

### 11.3 Evals changed

```sh
bash evals/selftest.sh
```

Each task verifier must fail on the unsolved fixture and pass after the
reference solution. A verifier that passes both states is not testing the
task. Tests/evals must remain deterministic and offline.

### 11.4 Ubuntu CI is silent or the runner disappears

Read [ci-ubuntu-wedge.md](ci-ubuntu-wedge.md) for the full incident. Key
lessons:

- distinguish one hanging test from a dead runner/VM;
- inherited child-process pipes can prevent log EOF after a supervisor dies;
- external `kill` availability and process-tree cleanup matter in slim images;
- cold caches and huge debug artifacts can create resource exhaustion that
  looks like a moving hang;
- preserve logs/artifacts first; blind cancellation can destroy the evidence.

Do not guess from the last visible test name alone. The hang may be in a child
process, build resource exhaustion or log draining rather than that test.

---

## 12. Write a useful diagnostic report

Before asking for help or opening a bug PR, collect:

```text
Commit/version:
OS/architecture:
Working directory (redact private parts):
Exact command or minimal test:
Expected contract:
Actual result, including first error:
Number of tests run (if Cargo):
Relevant logs with secrets removed:
Smallest fixture/reproduction:
Already ruled out:
Focused tests run after the fix:
Compatibility/platform impact:
```

### Fast decision tree

```text
Does it compile?
├─ No  → §1: first error, types/traits/imports/features.
└─ Yes
   ├─ Does the intended test run?
   │  └─ 0 tests → §2: package/target/filter/full name.
   ├─ Does it hang?
   │  └─ → §3: timeout, terminal result, sender, channel, process pipes.
   ├─ Wrong event/order/cancel?
   │  └─ → §4–5: record sequence and distinguish cancellation scopes.
   ├─ Provider/session/platform specific?
   │  └─ → §6–9: replay/fixture/copied data/target OS/feature matrix.
   └─ CI only?
      └─ → §11: same command, logs, resources, docs audit, incident guide.
```

### Core commands

```sh
# Fast compiler feedback
cargo check -p tack-tools

# Discover and select tests
cargo test -p tack-tools --lib -- --list
cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
cargo test -p tack-tools --lib truncate::tests::no_truncation_needed -- --exact

# Logs/backtraces
RUST_BACKTRACE=1 cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use -- --nocapture
RUST_LOG=tack_agent_core=debug cargo run -p tack-app -- --help

# Focused async/provider/session scenarios
cargo test -p tack-agent-core --test loop_tests rapid_stream_deltas_are_coalesced
cargo test -p tack-ai --test retry_tests retrying_provider_synthesizes_terminal_event_for_silent_producer
cargo test -p tack-session --lib rejects_seq_zero_and_malformed_writes

# Quality gates
cargo fmt --all -- --check
bash evals/docs-audit/static_check.sh
git diff --check
git status
```

The goal is not to memorize every failure mode. It is to make each failure
smaller, observable and reproducible until the root cause and the correct
regression test become clear.
