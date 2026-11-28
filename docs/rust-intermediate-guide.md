# Rust Intermediate Guide with Tack: From Reading Code to Engineering Changes

**English | [简体中文](rust-intermediate-guide.zh-CN.md)**

This is the second part of Tack's project-based Rust learning series. Read
[Learn Rust with Tack](rust-learning-guide.md) first, or make sure you can
explain structs/enums, ownership and borrowing, `Option`/`Result`, iterators,
basic traits, and the meaning of `async fn ... .await`.

This guide focuses on the next step: **how to reason about a non-trivial Rust
change before editing it**. You will study real Tack contracts, decorators,
cancellation, migration, property tests and benchmarks, then complete a
test-only provider-decorator exercise. No exercise requires an LLM API key or
a live provider.

Related references:

- [Architecture](architecture.md) — system structure and runtime flows.
- [Compatibility](compatibility.md) — external stability commitments.
- [Session v4 protocol](session-v4-protocol.md) — the normative current
  session format.
- [Contributing](../CONTRIBUTING.md) — CI and pull-request requirements.

> Paths and symbol names are intentional; line numbers are avoided. Excerpts
> marked “simplified” omit unrelated implementation details. The checked-out
> source remains authoritative.

## 0. What “intermediate” means here

Intermediate Rust is not about memorizing every lifetime syntax or writing
clever macros. In this project it means being able to answer five questions:

1. **Contract:** what must always be true before and after this function?
2. **Ownership:** who owns each value, and why does the API borrow, clone or
   consume it?
3. **Runtime:** what happens under concurrency, cancellation, failure and
   backpressure?
4. **Compatibility:** can old data and external peers still interoperate?
5. **Evidence:** which test, fixture, property or benchmark proves the change?

### Learning map

| Chapter | Engineering skill | Main Tack examples |
|---|---|---|
| 1 | Read contracts, not just control flow | `EventStream`, `AgentHooks`, agent events |
| 2 | Design ownership-efficient APIs | `transform_context`, `Cow`, custom `Debug` |
| 3 | Compose traits and test doubles | `Provider`, `RetryingProvider`, `ScriptedProvider` |
| 4 | Model errors and state transitions | `SessionError`, `StopReason`, retry terminal paths |
| 5 | Reason about async cancellation and backpressure | `tokio::select!`, bounded channels, `ChildTreeGuard` |
| 6 | Change persistent data safely | v4 codec, two-pass migration, atomic publication |
| 7 | Build a robust test strategy | scenario, replay, property and fuzz tests |
| 8 | Bound memory and measure performance | `OutputAccumulator`, Criterion benches |
| 9 | Handle features and platform-specific code | Cargo features, `cfg(unix)`, `cfg(windows)` |
| 10 | Complete a medium, test-only change | `RecordingProvider` decorator |
| 11 | Turn a bug into a reviewable PR | reproduction → invariant → minimal fix → evidence |

Work through the chapters in order, but keep the first guide open as a
reference. The objective is not to finish quickly; it is to make your compiler
and test runs answer better questions.

---

## 1. Read contracts and invariants before implementations

A **contract** is what callers and callees may rely on. An **invariant** is a
condition that must remain true throughout a structure's lifetime or a state
transition. Rust types can enforce some invariants at compile time; others
need runtime checks and tests.

### 1.1 A contract has more than a function signature

Consider `EventStream<T, R>` in `tack-ai/src/stream.rs`:

```rust
pub struct EventStream<T, R> {
    rx: EventRx<T>,
    result: oneshot::Receiver<R>,
}
```

The signature says there are incremental `T` events and one final `R`. The
full contract also says:

- `next().await` yields events and eventually returns `None`;
- `result(self).await` consumes the stream and returns the final value;
- every producer must call `end`/`finish`;
- provider errors are terminal `Error` events carrying a final message;
- dropping a producer without a final result is a producer bug, not an
  ordinary end-of-stream condition.

A refactor can preserve every field type and still break behavior by dropping
the sender on an early-return path. This is why reading only the `struct` is
insufficient.

**Practice:** inspect `AssistantMessageEventSender::finish`. Write the required
call sequence for both success and failure. Then inspect
`retrying_provider_synthesizes_terminal_event_for_silent_producer` in
`tack-ai/tests/retry_tests.rs` to see how the contract is defended when an
inner producer violates it.

### 1.2 Use types to make invalid states harder to represent

`BeforeToolCallOutcome` in `tack-agent-core/src/hooks.rs` models a decision:

```rust
pub enum BeforeToolCallOutcome {
    Allow,
    Block { reason: Option<String>, terminate: bool },
    Rewrite { args: Value },
}
```

This is more precise than returning `(bool, Option<Value>, Option<String>)`:
the data belonging to each decision is attached to that variant. Callers use
`match`, and adding a new decision forces a review of exhaustive matches.

When designing or modifying an API, ask:

- Can two Boolean flags describe an impossible combination?
- Does an optional field make sense for every enum variant?
- Should a one-shot operation consume `self`?
- Should a borrowed view be a slice rather than an owned `Vec`?
- Should parsing produce a validated type instead of passing raw strings on?

Do not over-engineer a new type for every small function. Add type-level
structure when it removes a real ambiguity or protects a real invariant.

### 1.3 Locate the contract's evidence

Use a three-pass reading method:

```sh
rg -n "pub struct EventStream|pub fn finish|pub async fn result" crates/tack-ai/src/stream.rs
rg -n "without_terminal|terminal_event|finish\(" crates/tack-ai/tests crates/tack-agent-core/tests
rg -n "AgentEvent::AgentEnd|StopReason::Error" crates/tack-agent-core/src/agent_loop.rs
```

1. **Declaration:** types and doc comments.
2. **Transitions:** constructors, mutating methods, terminal/error paths.
3. **Evidence:** tests that deliberately enter boundaries and invalid states.

For a large change, write a short contract note before editing:

```text
Inputs I may assume:
Outputs I must preserve:
Events and their order:
Errors and cancellation:
Owned versus borrowed data:
External compatibility:
Tests that prove each statement:
```

This one paragraph often reveals missing requirements before they become
compiler or review problems.

---

## 2. Design ownership-efficient API boundaries

The beginner lesson “avoid unnecessary clones” becomes an engineering question:
where should ownership cross a boundary, and what is the cost of the common
path?

### 2.1 Copy-on-write at the hook boundary

`AgentHooks::transform_context` has an important contract:

```rust
async fn transform_context(
    &self,
    _messages: &[AgentMessage],
) -> Option<Vec<AgentMessage>> {
    None
}
```

The input is borrowed. `None` means “pass the original context through,” so
the default path does not deep-clone the message history. `Some(messages)`
means the hook actually rewrote the context and supplies an owned replacement.

This is a **copy-on-write API expressed with `Option`**, even though it does
not use the `Cow` type. It optimizes the common no-op case without hiding the
allocation when rewriting occurs.

When changing this kind of API:

- do not return `Some(messages.to_vec())` just to indicate “unchanged”;
- preserve the distinction between “no rewrite” and “replace with an empty
  vector” (`Some(Vec::new())` is authoritative deletion);
- check the caller's fallback order before merging hook outputs;
- add a test for both no-op and authoritative-empty behavior.

Related scenario tests in `loop_tests.rs` include
`full_system_transform_can_delete_prompt_and_tools_without_fallback_or_session_mutation`
and `full_system_transform_replayed_prompt_and_empty_tools_are_authoritative`.

### 2.2 Borrow until ownership is necessary

`truncate_tail` uses `std::borrow::Cow<'_, str>` while assembling lines:

```rust
let mut output: Vec<Cow<'_, str>> = Vec::new();

// A complete input line needs no new String allocation.
output.push(Cow::Borrowed(*line));

// A truncated line must be owned.
output.push(Cow::Owned(truncated_line));
```

`Cow` (“clone on write”) is appropriate when most values can borrow but an
occasional branch must own a modified value. It is not automatically better:
the lifetime and enum complexity must buy a meaningful allocation saving.

A useful API checklist:

| Need | Likely parameter/return |
|---|---|
| Read text without retaining it | `&str` |
| Read a sequence without retaining it | `&[T]` |
| Store text beyond the call | `String` |
| Return a collection the caller owns | `Vec<T>` |
| Usually borrow, occasionally modify | `Cow<'_, T>` where appropriate |
| Share a long-lived implementation | `Arc<dyn Trait>` |
| Consume a one-shot producer | `self` by value |

Profile or inspect the hot path before introducing a complicated zero-copy
abstraction. Clarity is a feature.

### 2.3 Clone deliberately at task boundaries

`RetryingProvider::stream` clones `model`, `context`, `options`, callback and
`Arc` handles before `tokio::spawn(async move { ... })`. These clones have a
clear reason: the spawned task must own data after `stream` returns.

Distinguish:

- `inner.clone()` on `Arc<dyn Provider>`: clones a shared handle;
- `context.clone()`: clones the context data needed by independent attempts;
- `options.clone()`: gives each retry loop its own options value while the
  cancellation tokens inside still represent shared cancellation scopes;
- `event.final_message()`: clones the final message out of a borrowed event
  because the retry logic must forward the event and also inspect/move the
  result.

The intermediate question is not “how do I remove every clone?” but “which
clone expresses an ownership requirement, and which is merely hiding a poor
lifetime design?”

### 2.4 Implement `Debug` without exposing secrets or huge payloads

Several runtime types implement `std::fmt::Debug` manually. For example,
`AgentLoopConfig` prints selected fields such as model id and execution mode,
not every provider, hook, credential or tool payload.

A manual implementation is useful when:

- a trait object has no useful automatic `Debug` output;
- credentials or headers must not leak;
- a full transcript would make logs unusable;
- only a few fields identify the runtime state.

The workspace warns on missing `Debug` implementations. That does not mean
“derive `Debug` blindly”; it means provide intentional diagnostics.

### Exercise: allocation review without changing behavior

Choose `AssistantMessage::text`, `AgentHooks::transform_context`, and
`RetryingProvider::stream`. For each, write down:

1. borrowed inputs;
2. owned outputs;
3. clones on the common path;
4. clones only on slow/background paths;
5. one behavior that would break if a borrow were replaced with an owned
   default value.

Do not optimize yet. This exercise trains you to see cost and semantics at the
same time.

---

## 3. Compose behavior with traits instead of rewriting the core

Tack uses traits at provider, tool and hook boundaries. Intermediate Rust
requires understanding not just `impl Trait`, but how those boundaries compose.

### 3.1 Default methods and the null-object pattern

Every `AgentHooks` method has a default. The no-op implementation is:

```rust
#[derive(Clone, Debug, Default)]
pub struct NoopHooks;

#[async_trait]
impl AgentHooks for NoopHooks {}
```

This is sometimes called the **null-object pattern**: callers use a real trait
object that does nothing by default instead of checking `Option<Arc<dyn
AgentHooks>>` at every invocation.

Default methods are good for optional interception points, but they create a
decorator hazard: if `WrapperHooks` should delegate to an inner hook and you
forget to override a method, the default runs instead of the inner behavior.
When wrapping a trait with many defaults, explicitly decide how **every**
method delegates.

### 3.2 The decorator pattern: `RetryingProvider`

`RetryingProvider` implements the same `Provider` trait as its inner provider:

```rust
pub struct RetryingProvider {
    pub inner: Arc<dyn Provider>,
    pub policy: RetryPolicy,
    pub on_retry_scheduled: Option<RetryScheduledCallback>,
}
```

Conceptually:

```text
agent loop
   │
   ▼
RetryingProvider ── delegates each attempt ──▶ Arc<dyn Provider>
   │                                              │
   ├─ forwards incremental events                 ├─ real adapter in production
   ├─ classifies terminal errors                  └─ scripted mock in tests
   ├─ waits with cancellation during backoff
   └─ guarantees one terminal event/result
```

Because input and output contracts stay the same, the agent loop does not need
a separate “retrying agent loop.” This is the decorator pattern with dynamic
dispatch.

It also demonstrates why **contract preservation** matters more than simply
compiling:

- failed-attempt partial events are forwarded;
- a terminal success is forwarded and finishes the outer stream;
- cancellation during backoff returns `Aborted`;
- retry-only cancellation returns the last provider `Error`, not a user abort;
- an inner stream that closes without a terminal event must not leave the
  outer consumer hanging.

### 3.3 Generic closures with explicit future bounds

`retry_assistant_call` uses a different abstraction:

```rust
pub async fn retry_assistant_call<F, Fut>(
    mut produce: F,
    policy: RetryPolicy,
    cancel: CancellationToken,
    callbacks: RetryCallbacks,
) -> AssistantMessage
where
    F: FnMut() -> Fut + Send,
    Fut: Future<Output = AssistantMessage> + Send,
{
    // ...
}
```

Read this as:

- `F` is a closure/function that can be called repeatedly (`FnMut`);
- every call returns the same future type `Fut`;
- polling that future yields `AssistantMessage`;
- the bounds allow the retry future to cross the required async/thread
  boundary.

Use generics when the concrete producer type is known and static dispatch is
useful. Use `Arc<dyn Provider>` when heterogeneous implementations must be
stored behind one long-lived interface. Neither is universally “more Rust.”

### 3.4 Design test doubles at the same seam

`ScriptedProvider` implements `Provider`; `MockTool` implements `AgentTool`.
They replace infrastructure without changing `agent_loop`.

A good test double:

- implements the same contract, including terminal events;
- is deterministic;
- records only observations needed for assertions;
- can be stateful when the system makes repeated calls;
- avoids real credentials, remote services and wall-clock dependence where
  practical.

A poor mock returns whatever makes the happy path compile but violates stream
termination, repeats one tool call forever, or hides the exact concurrency
behavior being tested.

---

## 4. Treat errors and state transitions as part of the design

By now you know `Result<T, E>`. The next skill is choosing the right error
**boundary** and preserving state-machine semantics across it.

### 4.1 Four different error channels in Tack

| Boundary | Representation | Why |
|---|---|---|
| Focused I/O | `std::io::Result<T>` | The caller needs the original I/O category |
| Session domain | `SessionError` / `V4Error` enums | Structured categories and `From` conversion |
| Application entry | `anyhow::Result<T>` plus context | Convenient top-level diagnostics |
| Provider stream | `Error` event + final `AssistantMessage` | Errors travel through the same async stream as data |
| Tool execution | `Result<AgentToolResult, String>` | The loop converts failures into model-visible results |

Do not flatten every layer into `String` prematurely, and do not introduce a
large application-wide error enum just because structured errors are good.
Match the error type to the decisions callers must make.

### 4.2 Retry classification is policy, not just parsing

`is_retryable_assistant_error` first requires `StopReason::Error`, then
classifies the message. A transport-like string inside a successful response
is not a retryable assistant failure.

The implementation distinguishes examples such as:

- HTTP `503` versus a request id containing `503`;
- a transient overloaded response versus `insufficient_quota`;
- a temporary provider outage versus a persistent region/routing failure;
- cancellation versus an error worth retrying.

This logic is easy to regress with an overly broad substring. Tests in
`tack-ai/src/retry.rs` and `tack-ai/tests/retry_tests.rs` include lookalike
identifiers, numeric boundaries and mid-stream transport failures.

Run the focused classification tests:

```sh
cargo test -p tack-ai --lib non_retryable_table_covers_limits_and_lookalike_identifiers
cargo test -p tack-ai --test retry_tests classifier_transient_vs_quota
```

### 4.3 Every exit needs a defined terminal state

For a producer task, enumerate all exits:

```text
normal terminal event
terminal non-retryable error
retry, then success
retry budget exhausted
consumer dropped
user cancellation
retry-only cancellation
inner stream closed without terminal event
panic or unexpected failure (needs an explicit containment decision)
```

`RetryingProvider` is valuable reading because it handles these cases
explicitly and synthesizes a final error when the inner stream violates the
terminal contract. When you add a new `return`, `break`, `?` or `continue`,
ask which row of this table it implements.

### 4.4 A regression test should state the policy

A weak test name is `test_error_503`. A stronger name explains the rule, for
example `non_retryable_error_does_not_fallback` or
`retry_cancel_ends_backoff_with_last_error`.

When adding a case, include the negative neighbor as well:

```text
“503 temporary overload” must retry.
“request id 503xyz” must not manufacture an HTTP status.
“503 quota exceeded” must not retry merely because it contains 503.
```

That pair documents intent better than a single happy-path assertion.

---

## 5. Async engineering: cancellation, backpressure and cleanup

Async code becomes difficult when several things can finish at once. Tack's
implementation provides concrete examples of the required reasoning.

### 5.1 `tokio::select!` is a race between outcomes

A simplified backoff looks like:

```rust
tokio::select! {
    _ = options.cancel.cancelled() => {
        // End the whole run as Aborted.
    }
    _ = async {
        match &options.retry_cancel {
            Some(token) => token.cancelled().await,
            None => std::future::pending().await,
        }
    } => {
        // End only this retry backoff with the last provider Error.
    }
    _ = tokio::time::sleep(delay) => {
        // Start another attempt.
    }
}
```

`pending()` is useful when an optional branch must never complete. The two
cancellation scopes intentionally produce different final states. A refactor
that combines them into one token may still compile while breaking user-visible
semantics.

When writing `select!`, ask:

- What happens to losing futures? Are they cancellation-safe when dropped?
- Can a branch complete repeatedly and cause a busy loop?
- If a channel closes, do I disable that branch?
- Is there an explicit timeout for an operation that may never finish?
- Which terminal event/result is emitted in each branch?

### 5.2 Backpressure is a resource-management policy

Tack uses bounded channels at several hot boundaries:

- agent events: bounded queue with coalescing for replaceable streaming
  updates;
- bash stdout/stderr: bounded chunk channels so slow consumers apply
  backpressure to readers;
- provider event streams: unbounded receiver in the base primitive, with
  stronger handling at the agent boundary.

A bounded channel does not solve everything. You must still decide:

- which events may be coalesced or dropped;
- which events must never be lost;
- how ordering is preserved while draining an overflow mailbox;
- what happens when the consumer disappears;
- how large the queue can become in bytes, not just item count.

`rapid_stream_deltas_are_coalesced` verifies both fewer update events and
complete concatenated text. This is important: testing only “fewer events”
would allow a broken implementation that simply discards deltas.

Run these async regression scenarios:

```sh
cargo test -p tack-agent-core --test loop_tests rapid_stream_deltas_are_coalesced
cargo test -p tack-agent-core --test loop_tests pending_delta_flushes_when_provider_stalls
cargo test -p tack-ai --test retry_tests retry_cancel_ends_backoff_with_last_error
```

### 5.3 Dropping a future is not the same as cleaning up its resources

`LocalBashExecutor` uses `ChildTreeGuard` (simplified):

```rust
struct ChildTreeGuard {
    pid: u32,
    armed: bool,
}

impl Drop for ChildTreeGuard {
    fn drop(&mut self) {
        if self.armed {
            kill_process_tree(self.pid);
        }
    }
}
```

The executor disarms the guard on intentional completion. If the async future
is dropped before that point, `Drop` performs last-resort process-tree
cleanup. This is RAII: resource cleanup is attached to ownership and scope.

Do not assume `tokio::select!`, task abortion or returning early automatically
runs platform-specific cleanup that only exists in the normal success path.
Destructors run when values drop, but external resources may still need an
explicit guard and careful handling of process groups, files or locks.

### 5.4 Channel closure and drain semantics are behavior

The bash executor has two separate concerns:

1. wait for process completion/cancellation/timeout;
2. drain output already queued by reader tasks.

It deliberately does **not** wait indefinitely for pipe EOF: a detached
grandchild may inherit the pipe and keep it open. A bounded quiet window and a
maximum drain deadline preserve output without hanging forever.

This illustrates an advanced principle: “wait for all tasks” is not always the
correct structured-concurrency implementation. The correct condition depends
on the external process/pipe contract.

### 5.5 Locks and `.await`

Before holding a guard across `.await`, ask:

- Does the future need to be `Send`?
- Can another task need the same lock before this await completes?
- Is the critical section meant to protect only a short state mutation?
- Should this be a Tokio async mutex, or should the synchronous guard be
  dropped before awaiting?

Do not mechanically replace every `std::sync::Mutex` with `tokio::sync::Mutex`.
Short synchronous state updates often belong under a standard mutex; user I/O,
network requests and long waits usually do not belong inside either guard.

---

## 6. Persistent formats and migration: correctness over convenience

Changing an internal Rust struct is cheap compared with changing user data.
Tack permanently supports reading session formats v1–v4, defaults to writing
v4, and retains an explicit legacy v3 write path.

### 6.1 Separate storage shape from domain behavior

The v4 codec distinguishes headers and parses one transaction line:

```rust
pub fn parse_session_header(line: &str) -> Option<ParsedSessionHeader>;
pub fn parse_transaction(line: &str) -> Result<Vec<V4Write>, String>;
pub fn serialize_transaction(writes: &[V4Write]) -> String;
```

Notice three different contracts:

- header probing returns `Option` because a line may simply not be a
  recognized header;
- transaction parsing returns `Result` because malformed storage is an error;
- serialization returns `String` and relies on the typed values being
  serializable as an internal invariant.

`V4Write` uses `#[serde(tag = "kind")]`; nested entry data uses
`#[serde(flatten)]` for structural fields. These attributes are protocol
design, not cosmetic Rust annotations.

### 6.2 Validation must include semantic rules

`parse_transaction` does more than JSON deserialization. It validates that
sequence numbers are at least one. A syntactically valid JSON value can still
be an invalid transaction.

When changing a parser, test at least:

- valid single-write object;
- valid multi-write array;
- empty transaction array if allowed;
- malformed JSON;
- wrong tag/kind;
- semantically invalid values such as `seq = 0`;
- unknown future fields where forward compatibility requires ignoring them;
- torn final lines where the storage specification requires discarding them.

Run existing codec tests:

```sh
cargo test -p tack-session --lib detects_v4_and_legacy_v3_headers
cargo test -p tack-session --lib rejects_seq_zero_and_malformed_writes
```

### 6.3 Migration is a streaming and crash-safety problem

`migrate_v3_to_v4` uses two passes:

1. build a structural index without retaining every payload;
2. stream the file again and materialize retained v4 entries, caching only
   messages needed for compaction tails.

It also:

- preserves unknown/extension data according to migration policy;
- keeps the original as `<path>.bak`;
- stages output in a same-directory temporary file;
- publishes with a platform-aware rename;
- preserves encryption state and refuses undecryptable input.

A one-line `read_to_string` → transform → `write` migration would be simpler
Rust and much worse engineering: high memory use, possible data loss on
failure, and no safe recovery.

### 6.4 The compatibility checklist

Before touching session/protocol code:

1. Read [compatibility.md](compatibility.md) and the normative format doc.
2. Identify whether the change is internal, additive or wire-breaking.
3. Keep old readers/writers and migrations available as required.
4. Add old-version fixtures, new-version round-trips and failure cases.
5. Test crash/failure behavior, not just a successful migration.
6. Update both language versions of affected docs.
7. Do not “clean up” unknown fields or records that compatibility requires
   preserving.

For a first storage-related change, add a test to an existing codec rather
than introducing v5 or changing a serialized attribute.

---

## 7. Build a layered test strategy

Different test kinds answer different questions. A mature change chooses the
smallest evidence that covers the actual risk.

### 7.1 Scenario tests: verify component interaction

`loop_tests.rs` drives the agent loop with scripted providers and mock tools.
Use scenario tests for event order, fallback, cancellation, hook order and
parallel/sequential tool behavior.

Examples:

```sh
cargo test -p tack-agent-core --test loop_tests parallel_execution_order_guarantees
cargo test -p tack-agent-core --test loop_tests cancel_mid_tool_batch_aborts_remaining_tool_calls_sequential
cargo test -p tack-agent-core --test loop_tests before_tool_call_block_produces_error_result
```

Read assertions before setup when a test is long: the expected contract tells
you which fixtures matter.

### 7.2 Replay/fixture tests: reproduce an external transcript

Provider replay tests feed recorded SSE/wire inputs through adapters. They are
appropriate for incremental parsing and vendor-specific event translation.
Keep fixtures deterministic and sanitized; never replace them with live API
calls in CI.

A good replay fixture includes difficult chunk boundaries, not only an entire
response delivered at once. Parser bugs often appear between two chunks.

### 7.3 Property tests: state an invariant over generated inputs

`tack-session/tests/jsonl_proptests.rs` checks both:

- arbitrary lines do not panic the parser;
- valid message entries survive serialization round-trips.

A simplified property looks like:

```rust
proptest! {
    #[test]
    fn session_line_parse_never_panics(line in ".*") {
        let _ = SessionLine::parse(&line);
    }
}
```

Useful properties include:

- parser never panics on arbitrary bytes/text;
- encode → decode returns the original value;
- splitting input at every boundary equals parsing the whole input;
- output never exceeds a documented resource budget;
- an optimized implementation equals a simple reference implementation.

Avoid properties that merely repeat the same formula as the implementation;
they cannot catch a shared misunderstanding.

### Exercise: add a property test for `count_lines`

Inside the existing test module in `tack-tools/src/truncate.rs`, add:

```rust
use proptest::prelude::*;

proptest! {
    #[test]
    fn count_lines_matches_simple_reference(text in ".*") {
        let reference = split_lines_for_counting(&text).len();
        prop_assert_eq!(count_lines(&text), reference);
    }
}
```

This compares the allocation-free optimized function with the simpler
line-splitting implementation in the same file. Run:

```sh
cargo test -p tack-tools --lib count_lines_matches_simple_reference
```

If it fails, save the minimized input and turn it into an ordinary regression
test as well. Property testing and example-based testing complement each
other.

### 7.4 Fuzz tests: search hostile input shapes over time

The separate `fuzz/` workspace targets public parsing surfaces such as session
lines, CBOR payloads, JSON repair and extension envelopes. `session_line`
checks parse/re-serialize/re-parse without panicking.

With `cargo-fuzz` installed, an example command is:

```sh
cargo +nightly fuzz run session_line
```

Fuzzing is not a replacement for deterministic tests. When it finds a crash:

1. save the artifact;
2. reproduce it;
3. minimize it;
4. add a normal regression or property test;
5. fix the bug;
6. rerun the fuzz target.

Do not run fuzzers against production credentials or services, and do not add
a fuzz dependency to the main workspace casually.

### 7.5 Make async tests deterministic

- Prefer explicit channels over arbitrary sleeps for synchronization.
- If testing a timer, allow scheduling tolerance and assert semantic outcomes.
- Put a timeout around an operation that would hang on a contract violation.
- Ensure every mock provider emits a terminal event/result.
- Avoid shared environment/global state, or serialize and restore it carefully.
- Use `tempfile` and platform temp directories rather than hard-coded `/tmp`.

A test that fails once every fifty CI runs is not “mostly reliable”; it is a
concurrency bug in the test or product that needs investigation.

---

## 8. Bound resources first, then measure performance

Performance work starts with unbounded behavior and algorithmic complexity,
not with micro-optimizing every line.

### 8.1 Find the resource budget

`OutputAccumulator` in `tack-tools/src/accumulator.rs` has several budgets:

- a bounded in-memory output head;
- spillover to a full temporary output file;
- a hard spill-file cap to avoid filling the disk;
- truncated model-visible snapshots;
- a stable persisted path reused across snapshots.

Its `append(&mut self, data: &[u8])` borrows incoming chunks and transfers only
between internal buffers/files as needed. This is ownership in service of a
resource policy.

Other budgets in the project include bounded event queues, UTF-8-safe output
truncation and streaming migration with a structural index rather than all
payloads in memory.

When reviewing a change, ask what happens with:

- an infinite or multi-gigabyte output stream;
- a stalled consumer;
- ten thousand session entries;
- many simultaneous background tasks;
- very large images or messages;
- a provider that emits tiny deltas at high frequency.

### 8.2 Inspect complexity before allocation micro-tuning

Examples of complexity questions:

- Does every new token rescan or clone the entire transcript?
- Does finding a session entry scan the vector for every parent, producing
  quadratic behavior?
- Does a snapshot serialize the full output on every poll?
- Does a renderer redraw every line when only one line changed?

`build_session_path` builds a `HashMap` before walking parents to avoid
repeated linear searches. `OutputAccumulator::len` is O(1) so live viewers do
not need to snapshot to detect growth.

### 8.3 Use Criterion with realistic inputs

Tack has benches for session parsing, CBOR framing, streaming JSON and TUI
work. Run the bench relevant to your change:

```sh
cargo bench -p tack-session --bench session_parse
cargo bench -p tack-protocol --bench cbor_framing
cargo bench -p tack-ai --bench streaming_json
cargo bench -p tack-tui --bench render
```

`session_parse` is particularly instructive:

- it uses realistic JSONL entries and long tool output;
- it checks that samples take the typed parser path, so schema drift cannot
  silently benchmark a cheap fallback;
- it measures several input sizes;
- it uses `black_box` to stop the optimizer from discarding the measured work.

Compare before/after on the same machine and workload. Do not treat one noisy
run as proof. Keep the functional tests green, record the criterion summary in
a performance PR, and never introduce a network dependency to obtain a bench
input.

### 8.4 A safe optimization workflow

1. Write or identify a correctness test and a realistic benchmark.
2. Measure the unmodified baseline.
3. State the expected complexity/allocation improvement.
4. Make one focused change.
5. Run normal and property tests.
6. Measure again and inspect whether the expected path is actually exercised.
7. Revert the optimization if the gain is noise but the code is harder to
   understand.

---

## 9. Features and platform-specific Rust

### 9.1 `#[cfg]` changes what gets compiled

Examples in Tack include:

```rust
#[cfg(unix)]
fn set_dir_private(path: &Path) { /* Unix permissions */ }

#[cfg(not(unix))]
fn set_dir_private(_path: &Path) {}
```

This provides the same function name on different targets with platform-
appropriate implementations. Other code uses `#[cfg(windows)]` for Windows job
objects, process handling and Git Bash behavior.

Rules for safe changes:

- keep the cross-platform API contract aligned;
- do not reference platform-only imports/types in unguarded code;
- test path, permission and process semantics, not only compilation;
- use `std::env::temp_dir()` and `Path`/`PathBuf` rather than assuming `/tmp`
  or `/` separators;
- read the existing comments explaining platform behavior before simplifying.

CI runs on Linux, Windows and macOS. Your local OS passing does not cover the
other implementations.

### 9.2 Cargo features are a different axis

`cfg(unix)` selects a target platform; Cargo features select optional package
functionality. `tack-app` has default `ext` and `wasm` features and opt-in
`mermaid` support.

Useful compile checks are:

```sh
cargo check -p tack-app --no-default-features
cargo check -p tack-app --features mermaid
```

The second enables a larger rendering dependency stack and can take longer.
Feature changes require checking both enabled and disabled combinations and
keeping feature documentation synchronized.

Do not confuse:

- **target-specific dependency/code** (`cfg(windows)`);
- **optional feature dependency** (`dep:...` activated by a feature);
- **runtime settings** (`features.*` in Tack settings), which are not Cargo
  features even though the word is the same.

---

## 10. Capstone: write a transparent provider decorator in tests

This exercise combines ownership, trait objects, asynchronous streams and
scenario testing without changing production behavior. You will add a
`RecordingProvider` to `crates/tack-agent-core/tests/loop_tests.rs`.

### 10.1 Requirements

The decorator must:

1. wrap an `Arc<dyn Provider>`;
2. record each borrowed `Context` as an owned clone before delegation;
3. return the inner provider's stream unchanged, preserving all event order,
   errors, cancellation and final-result behavior;
4. let a test assert that exactly one provider call occurred for a simple
   text-only response;
5. perform no network access.

Returning the inner stream unchanged is intentional. Forwarding every event
manually would create additional terminal/cancellation failure modes and make
the exercise less focused.

### 10.2 Add the decorator

Place this after `ScriptedProvider`'s implementation in `loop_tests.rs`:

```rust
#[derive(Debug)]
struct RecordingProvider {
    inner: Arc<dyn Provider>,
    contexts: Arc<Mutex<Vec<Context>>>,
}

impl Provider for RecordingProvider {
    fn stream(
        &self,
        model: &Model,
        context: &Context,
        options: StreamOptions,
    ) -> AssistantMessageEventStream {
        self.contexts.lock().unwrap().push(context.clone());
        self.inner.stream(model, context, options)
    }
}
```

Analyze it before continuing:

- `Arc<dyn Provider>` permits any concrete inner provider.
- `Arc<Mutex<Vec<Context>>>` lets the test retain an observation handle after
  moving the provider into `AgentLoopConfig`.
- The lock is released at the end of the `push` statement, before the inner
  stream is created; no guard is held across an await.
- `context.clone()` is necessary because the test outlives this borrowed call.
- `Provider::complete` still works through its default implementation, which
  calls this overridden `stream`.

### 10.3 Add a scenario test

Add this near `multi_turn_tool_use`:

```rust
#[tokio::test]
async fn recording_provider_preserves_stream_and_records_context() {
    let inner = ScriptedProvider::with_scripts(vec![assistant_text("done")]);
    let contexts = Arc::new(Mutex::new(Vec::new()));
    let provider = Arc::new(RecordingProvider {
        inner,
        contexts: contexts.clone(),
    });

    let stream = agent_loop(
        vec![AgentMessage::user("go")],
        AgentContext {
            system_prompt: None,
            messages: vec![],
            tools: vec![],
        },
        make_config(provider, Arc::new(NoopHooks)),
        CancellationToken::new(),
    );

    let (_events, messages) = collect_events(stream).await;

    assert_eq!(contexts.lock().unwrap().len(), 1);
    assert!(matches!(
        messages.last(),
        Some(AgentMessage::Assistant(message)) if message.text() == "done"
    ));
}
```

Run:

```sh
cargo test -p tack-agent-core --test loop_tests recording_provider_preserves_stream_and_records_context
cargo test -p tack-agent-core --test loop_tests
```

### 10.4 Review your own implementation

Answer these questions in a pretend PR description:

1. Why is `RecordingProvider` a decorator rather than a new agent-loop mode?
2. Why does `make_config` accept `Arc<RecordingProvider>` where
   `Arc<dyn Provider>` is expected?
3. What would happen if the decorator tried to return `inner.complete(...)`
   instead of the stream?
4. Which stream guarantees are preserved automatically by returning the inner
   stream?
5. Why is the assertion on final text insufficient without the context-count
   assertion?

### Optional follow-up, not a first PR

Design an event-forwarding decorator that counts terminal events. Before
writing it, specify consumer-drop behavior, silent-inner-stream behavior and
both cancellation outcomes. Compare your design with `RetryingProvider`. Do
not add manual forwarding to the simple exercise without tests for those
paths.

---

## 11. Turn a bug into a focused, reviewable PR

Use this workflow for a medium change.

### Step 1: Reproduce and narrow

- Capture the smallest input/event sequence that fails.
- Identify the public or internal contract being violated.
- Rule out local credentials, machine-specific CLIs and network access.
- Find the closest existing test module and helper.

Write a one-sentence invariant:

```text
When ___, the implementation must ___ even if ___.
```

Example: “When an inner provider closes without a terminal event, the outer
stream must still finish with an error instead of hanging, even after retry
budget is exhausted.”

### Step 2: Add a failing characterization/regression test

- Put it at the narrowest seam that reproduces the behavior.
- Assert the invariant, not incidental implementation details.
- Include a neighboring negative case when classification is involved.
- Confirm it fails for the intended reason before fixing production code.

For async code, add a timeout so a bug produces a failure rather than a hung
job.

### Step 3: Make the minimal production change

- Avoid unrelated cleanup and broad renames.
- Preserve ownership and external API shapes unless the design requires a
  deliberate change.
- Recheck every early return introduced by `?`, `return`, `break` or
  cancellation.
- Explain why in comments when the next reader could otherwise repeat the
  bug.

### Step 4: Scale evidence to risk

```sh
# Focused tests while iterating.
cargo test -p <package> <test-filter>

# Package tests after the focused test passes.
cargo test -p <package>

# Formatting and lints.
cargo fmt --all
cargo clippy -p <package> --all-targets -- -D warnings

# Final CI-equivalent checks before a normal PR.
cargo test --locked --workspace
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

Add migration/fixture tests for storage, affected-platform verification for
`cfg` code, and matching Criterion results for hot paths. Run
`evals/selftest.sh` after anything under `evals/` changes.

### Step 5: Review the diff like a maintainer

```sh
git diff --check
git diff
git status
```

Checklist:

- Is there exactly one logical change?
- Does the test fail on the old implementation?
- Are error/cancellation/terminal paths covered?
- Are external formats unchanged or deliberately migrated/documented?
- Are tests deterministic and offline?
- Are English and zh-CN docs synchronized?
- Is a CHANGELOG entry needed for user-visible behavior?
- Is the Conventional Commit scoped to the actual change?

A useful PR description contains: symptom, root cause, invariant, minimal fix,
tests run, compatibility impact and remaining platform/performance risk.

---

## 12. What to learn next

### A structured four-project progression

1. **Test-only property change:** add
   `count_lines_matches_simple_reference` and run the full `tack-tools` library
   suite.
2. **Test-only decorator:** complete `RecordingProvider`, then run all
   `loop_tests`.
3. **Small bug fix:** choose one existing parser/retry/cancellation boundary;
   add a failing regression test and make the smallest fix.
4. **Measured optimization or feature:** only after the previous steps, change
   one hot path with a benchmark, or add one well-scoped behavior with docs
   and compatibility review.

### Self-check questions

1. Why can a type-correct stream refactor still hang its consumer?
2. Why does `transform_context` return `Option<Vec<_>>` instead of always
   returning `Vec<_>`?
3. What is the difference between cloning an `Arc` and cloning a `Context`?
4. Why must a decorator consider methods with default implementations?
5. Why are user cancellation and retry-only cancellation different outcomes?
6. Why does a bounded channel still require event-loss/order decisions?
7. Why does bash execution need both cancellation handling and a `Drop` guard?
8. Why is v3→v4 migration implemented in two passes instead of loading the
   entire file?
9. What makes a property test different from a large table of examples?
10. Why can a faster benchmark be invalid if fixtures fall onto a different
    parser path?
11. What evidence is needed beyond “works on my OS”?
12. Can you explain your capstone patch in terms of contracts rather than
    syntax?

If you can answer these with Tack examples, you are ready to work on focused
issues with review feedback. The next skill is not more syntax; it is learning
to make smaller, better-evidenced changes.

---

## Appendix A: Intermediate command map

```sh
# Contracts and implementations
rg -n "pub trait Provider|struct RetryingProvider|impl Provider" crates
rg -n "terminal_event|retry_cancel|coalesced" crates/*/tests crates/*/src

# Async and retry scenarios
cargo test -p tack-agent-core --test loop_tests rapid_stream_deltas_are_coalesced
cargo test -p tack-ai --test retry_tests retry_cancel_ends_backoff_with_last_error
cargo test -p tack-agent-core --test loop_tests cancel_mid_tool_batch_aborts_remaining_tool_calls_sequential

# Codec and properties
cargo test -p tack-session --lib rejects_seq_zero_and_malformed_writes
cargo test -p tack-session --test jsonl_proptests
cargo test -p tack-protocol --test framing_proptests
cargo test -p tack-tools --lib count_lines_matches_simple_reference

# Feature combinations
cargo check -p tack-app --no-default-features
cargo check -p tack-app --features mermaid

# Benchmarks (only for the affected hot path)
cargo bench -p tack-session --bench session_parse
cargo bench -p tack-protocol --bench cbor_framing
cargo bench -p tack-ai --bench streaming_json
cargo bench -p tack-tui --bench render

# Optional fuzzing (requires nightly + cargo-fuzz)
cargo +nightly fuzz run session_line
```

## Appendix B: Common intermediate failure patterns

| Symptom | Likely missing reasoning |
|---|---|
| Test hangs instead of failing | Missing timeout, terminal result or sender close |
| Retry behavior changes after refactor | Two cancellation scopes were accidentally merged |
| UI shows stale or missing text | Coalescing/order/delta completeness not preserved |
| Memory grows with consumer stall | Missing backpressure or an unbounded clone queue |
| Process survives a cancelled future | Cleanup exists only on normal return; no drop guard |
| Old session cannot open | Compatibility/read/migration path was treated as cleanup |
| Migration uses too much memory | Whole-file materialization replaced streaming design |
| Property test finds a rare boundary | Missing minimized deterministic regression test |
| Benchmark improves unrealistically | Work optimized away or fixture no longer exercises real path |
| Windows CI fails only | Hard-coded paths/shell/process assumptions or unguarded `cfg` |
| Decorator silently loses behavior | A default trait method was not delegated |

## Appendix C: Further Rust reading

Use these after the relevant chapter, rather than reading everything upfront:

- [The Rust Book: generic types, traits and lifetimes](https://doc.rust-lang.org/book/ch10-00-generics.html)
- [The Rust Book: smart pointers](https://doc.rust-lang.org/book/ch15-00-smart-pointers.html)
- [The Rust Book: fearless concurrency](https://doc.rust-lang.org/book/ch16-00-fearless-concurrency.html)
- [The Rust Book: object-oriented features and trait objects](https://doc.rust-lang.org/book/ch18-00-oop.html)
- [Async Book](https://rust-lang.github.io/async-book/)
- [Tokio channels](https://tokio.rs/tokio/tutorial/channels)
- [Tokio select](https://tokio.rs/tokio/tutorial/select)
- [CancellationToken](https://docs.rs/tokio-util/latest/tokio_util/sync/struct.CancellationToken.html)
- [Proptest Book](https://proptest-rs.github.io/proptest/intro.html)
- [Criterion.rs](https://bheisler.github.io/criterion.rs/book/index.html)
- [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html)

Return to the code after each reference chapter and identify one place where
Tack uses the concept, one invariant it protects, and one test that would fail
if the invariant were broken.

When you are ready to apply the workflow, continue with the
[First-PR Workshop](first-pr-workshop.md) and keep the
[Debugging Guide](debugging-guide.md) nearby for symptom-oriented troubleshooting.
