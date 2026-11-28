# Learn Rust with Tack: A Project-Based Beginner Guide

**English | [简体中文](rust-learning-guide.zh-CN.md)**

This guide teaches Rust by reading and changing small, real parts of Tack. It
is for readers who have written a little code in any language but have not
used Rust before. No Rust, LLM, TypeScript, or agent-framework background is
required.

The guide complements rather than replaces:

- [Onboarding](onboarding.md): where features live and how runtime data flows.
- [Architecture](architecture.md): the system's design and invariants.
- [Contributing](../CONTRIBUTING.md): the pull-request and CI rules.
- [Compatibility](compatibility.md): which external formats must not break.

> **Source stability:** paths and symbol names below are intentional; line
> numbers are avoided because they drift. Short excerpts marked “simplified”
> omit unrelated fields or arms. Always use the checked-out source as the
> authority. The current default session format is v4, with permanent v1–v4
> read compatibility; examples using `SessionEntry` are teaching the shared
> typed model, not claiming that every file is legacy v3.

## 0. How to use this guide

Do not try to read Tack from `main.rs` top to bottom. Use this loop instead:

1. **Read one concept** in this guide.
2. **Open the named symbol** in the repository.
3. **Predict** what a small test or program will do.
4. **Run it** and let the compiler or test correct your model.
5. **Explain the result aloud** in one or two sentences.

The first successful build and all exercises below work without an LLM API
key. Cargo may need network access **once** to download the toolchain and
crates; the tests themselves must not contact live providers or services.

### Learning route

| Stage | Rust concepts | Tack files | Result |
|---|---|---|---|
| 1 | Cargo, functions, variables, basic types | `tack-tools/src/truncate.rs` | Build and run one test |
| 2 | Structs, enums, `match` | `tack-ai/src/types.rs`, `tack-agent-core/src/event.rs` | Read domain events |
| 3 | Ownership, borrowing, lifetimes | `tack-ai/src/stream.rs`, `tack-session/src/context.rs` | Understand common compiler errors |
| 4 | `Option`, `Result`, `?` | `tack-tools/src/read.rs`, `tack-session/src/manager.rs` | Follow fallible code |
| 5 | Iterators, generics, traits | `tack-agent-core/src/tool.rs`, `tack-ai/src/provider.rs` | Understand extension boundaries |
| 6 | Serde and modules | `tack-session/src/entry.rs`, crate `lib.rs` files | Understand data shapes and exports |
| 7 | Async, channels, cancellation | `tack-ai/src/stream.rs`, `tack-agent-core/src/agent_loop.rs` | Follow one agent turn |
| 8 | Tests and contribution workflow | `tack-agent-core/tests/loop_tests.rs` | Make a tested first change |

A comfortable pace is four weeks, but the stages are checkpoints, not a
deadline. Do not start with provider adapters, the TUI renderer, or the full
agent loop; they combine several concepts at once.

---

## 1. Install Rust and get the first green test

### 1.1 Understand the tools

Install Rust with [rustup](https://rustup.rs/). You will use four related but
different tools:

| Tool | Responsibility |
|---|---|
| `rustup` | Installs and selects Rust toolchains |
| `rustc` | Compiles Rust source; usually invoked by Cargo |
| `cargo` | Builds packages, resolves dependencies, runs tests and binaries |
| `rustfmt` / `clippy` | Format code / lint suspicious or unidiomatic code |

From the repository root, run:

```sh
rustc --version
cargo --version
rustup show active-toolchain
```

`rust-toolchain.toml` selects the repository's development toolchain
automatically and requests `rustfmt` and `clippy`. Three version concepts are
different:

- **Toolchain channel**: the compiler used for this checkout (currently
  `1.98.0` in `rust-toolchain.toml`).
- **MSRV**: `rust-version = "1.85"` is the minimum language/toolchain
  compatibility declaration at workspace level, not the compiler you must use
  for daily development.
- **Edition**: `edition = "2024"` selects language semantics. An edition is
  not a compiler version.

Do not casually change any of them. In particular, dependencies may impose a
higher effective minimum on some crates; see the comment in the root
`Cargo.toml`.

### 1.2 Use cheap feedback first

A full release build is not the best learning loop. Start with one library:

```sh
# Type-check one package without linking the final application.
cargo check -p tack-tools

# Build its test binary and run tests whose names contain this filter.
cargo test -p tack-tools no_truncation_needed

# Run the binary's help; no model configuration is needed.
cargo run -p tack-app -- --help
```

The `--` separates Cargo's arguments from the program's arguments. Thus:

```sh
cargo run -p tack-app -- --help
#                     ^^ Cargo stops parsing here; --help belongs to tack.
```

The first build can take a while because Cargo downloads and compiles
dependencies. Later incremental builds are much faster. If dependencies are
already cached and you explicitly want an offline check, add `--offline`; do
not assume a fresh machine can build offline.

Useful build profiles:

```sh
cargo build -p tack-app                         # dev: fastest normal iteration
cargo build --profile release-fast -p tack-app # optimized local build
cargo build --release -p tack-app              # distribution-style build
```

The dev binary is `target/debug/tack` (`tack.exe` on Windows). The release
binary is `target/release/tack`. `release-fast` is intended for local optimized
builds; `release` enables more expensive whole-program optimization.

### 1.3 Configure an editor

Use an editor backed by **rust-analyzer** (or RustRover's Rust support). The
most useful beginner features are:

- go to definition;
- find references;
- inferred-type hints;
- compiler diagnostics in the editor;
- rename symbol rather than textual search-and-replace;
- run an individual `#[test]` from the editor.

Keep a terminal available. Editor indexing is helpful but Cargo is the source
of truth for CI-equivalent checks.

**Checkpoint:** `cargo test -p tack-tools no_truncation_needed` passes. If it
fails, read §14 before changing any code.

---

## 2. Cargo's mental model: workspace, package, crate, target, module

These words are not interchangeable:

- A **workspace** is a group of packages sharing one `Cargo.lock` and `target/`.
- A **package** is a directory with a `Cargo.toml` and a package name such as
  `tack-ai`. Cargo commands select packages with `-p`.
- A **crate** is a compilation unit: one library or one binary. Beginners can
  initially treat package and crate as nearly one-to-one, but a package can
  contain several targets.
- A **target** is something Cargo can build: `src/lib.rs`, `src/main.rs`, a
  file in `examples/`, an integration test in `tests/`, or a benchmark.
- A **module** is a namespace inside a crate, usually introduced by `mod` and
  often backed by a `.rs` file.

The root `Cargo.toml` is a **virtual workspace manifest**: it defines members
and shared dependency versions but is not itself the `tack` package. The
workspace contains ten library/application packages plus the `xtask`
automation package.

| Package | Beginner-friendly role |
|---|---|
| `tack-ai` | Shared model types, streaming primitive, provider trait and adapters |
| `tack-agent-core` | Agent loop, events, hooks and tool traits |
| `tack-session` | Session models, context projection, persistence and migration |
| `tack-tools` | Built-in tools and small pure utilities such as truncation |
| `tack-app` | The `tack` binary and all run-mode assembly |
| `tack-tui` | Terminal rendering components |
| `tack-protocol` | Remote-session schemas and framing |
| `tack-ext` | Extension protocol and process host |
| `tack-ext-sdk` | Rust SDK for extensions |
| `tack-ext-wasm` | Sandboxed WASM extension carrier |
| `xtask` | Repository automation, not a runtime library |

A crate package inherits shared settings like this:

```toml
[package]
name = "tack-agent-core"
version.workspace = true
edition.workspace = true

[dependencies]
tack-ai.workspace = true
serde.workspace = true

[lints]
workspace = true
```

Important consequences:

1. `cargo test -p tack-agent-core` is narrower and faster than
   `cargo test --workspace`.
2. Internal paths such as `tack-ai = { path = "crates/tack-ai" }` connect
   packages inside the workspace.
3. `Cargo.lock` is committed. CI uses `--locked`; dependency or workspace
   version changes must update the lockfile deliberately.
4. Workspace lints deny `unsafe_code` and production `clippy::unwrap_used`.
   Test modules can explicitly opt back into `unwrap_used`.

Try these read-only Cargo queries:

```sh
cargo metadata --no-deps --format-version 1
cargo tree -p tack-agent-core
cargo test -p tack-tools -- --list
```

`metadata` is verbose; piping it into a JSON tool is optional. The key lesson
is to ask “which package/target am I building?” whenever a command behaves
unexpectedly.

---

## 3. Functions, values and expressions in a real utility

Open `crates/tack-tools/src/truncate.rs` and find `format_size`:

```rust
pub fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1}MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
```

This small function teaches a lot:

- `pub` exports the item from its module.
- `fn format_size(bytes: usize) -> String` declares one argument and an owned
  string return value.
- `usize` is an unsigned integer sized for indexing and sizes on the target.
- `format!` builds a `String`; `{bytes}` captures a local by name, while
  `{:.1}` formats one decimal place.
- `as f64` explicitly converts the integer to a floating-point number.
- Rust is expression-oriented. The final `if` expression has no semicolon, so
  its value is returned. Adding a semicolon would discard that value and cause
  a type error.

Compare it with `count_lines`:

```rust
pub fn count_lines(content: &str) -> usize {
    if content.is_empty() {
        return 0;
    }
    let newlines = content.as_bytes().iter().filter(|&&b| b == b'\n').count();
    newlines + usize::from(!content.ends_with('\n'))
}
```

New ideas:

- `&str` is a borrowed string view; the function does not take ownership.
- `return 0;` is an early return. The last line is the normal tail expression.
- `let` binds a name. Bindings are immutable by default.
- `!` negates a Boolean; `usize::from(bool)` maps `false → 0`, `true → 1`.
- Method chains (`as_bytes().iter().filter(...).count()`) are lazy until a
  consumer such as `count()` drives them.

### Basic type vocabulary

| Rust | Meaning | Example |
|---|---|---|
| `bool` | Boolean | `true` |
| `u32`, `u64`, `usize` | Unsigned integers | `100_000usize` |
| `i32`, `i64` | Signed integers | `-42i32` |
| `f64` | Floating point | `0.5` |
| `char` | One Unicode scalar value | `'中'` |
| `String` | Owned, growable UTF-8 text | `String::from("hi")` |
| `&str` | Borrowed UTF-8 text | `"hi"` or `s.as_str()` |
| `Vec<T>` | Owned growable sequence | `vec![1, 2]` |
| `&[T]` | Borrowed sequence slice | `&values[..]` |
| `(A, B)` | Tuple | `(200, "ok")` |
| `()` | Unit, meaning no useful value | `println!("x")` returns it |

Use `mut` only when rebinding or mutation is needed:

```rust
let mut text = String::from("hello");
text.push_str(" world"); // Borrow `text` mutably for this operation.
let answer = 42;        // No mutation: no `mut` needed.
```

### Standalone syntax lab

Create `tack_rust_lab.rs` **outside the repository**, paste the following, and
run `rustc tack_rust_lab.rs` followed by `./tack_rust_lab`
(`tack_rust_lab.exe` on Windows):

```rust
fn describe_size(bytes: usize) -> String {
    let label = if bytes < 1024 { "small" } else { "large" };
    format!("{label}: {bytes} bytes")
}

fn main() {
    let mut total = 0usize;
    for n in [10, 20, 30] {
        total += n;
    }
    assert_eq!(total, 60);
    println!("{}", describe_size(total));
}
```

Experiment one change at a time: remove `mut`, add a semicolon after the `if`
expression, or return `&str` instead of `String`. Read the compiler error before
undoing the change. This is deliberate compiler-driven learning.

---

## 4. Structs, enums and exhaustive pattern matching

Rust uses structs for records and enums for a value that is exactly one of
several alternatives.

### 4.1 Structs and generated implementations

`AgentToolResult` in `tack-agent-core/src/tool.rs` is a record:

```rust
#[derive(Clone, Debug)]
pub struct AgentToolResult {
    pub content: Vec<InputContentBlock>,
    pub details: Value,
    pub usage: Option<Usage>,
    pub terminate: bool,
    pub added_tool_names: Option<Vec<String>>,
}
```

`#[derive(...)]` asks the compiler to generate common trait implementations:

- `Clone`: explicit `.clone()` support;
- `Debug`: `{:?}` / `{value:#?}` formatting;
- `PartialEq`, `Eq`: equality comparisons;
- `Default`: `Type::default()`;
- `Serialize`, `Deserialize`: Serde conversion;
- `JsonSchema`: Schemars JSON-schema generation.

Derives are not inheritance and do not add fields. They implement behavior
defined by traits.

Construct values with named fields and use field access:

```rust
let result = AgentToolResult::text("done");
assert!(!result.terminate);
assert_eq!(result.usage, None);
```

`AgentToolResult::text` is an **associated function** because it has no `self`
parameter. Methods such as `is_terminal(&self)` are called with dot syntax.
Common receiver forms are covered in §5.

### 4.2 Enums are data-bearing alternatives

`StopReason` in `tack-ai/src/types.rs` has fieldless variants:

```rust
pub enum StopReason {
    Pending,
    Stop,
    Length,
    ToolUse,
    Error,
    Aborted,
    Deferred,
}
```

`Message` in the same file has tuple-style variants, each carrying a different
struct:

```rust
#[serde(tag = "role")]
pub enum Message {
    System(SystemMessage),
    User(UserMessage),
    Assistant(AssistantMessage),
    ToolResult(ToolResultMessage),
}
```

`AgentEvent` in `tack-agent-core/src/event.rs` demonstrates struct-style enum
variants:

```rust
pub enum AgentEvent {
    AgentStart,
    AgentEnd { messages: Vec<AgentMessage> },
    ToolExecutionEnd {
        tool_call_id: String,
        tool_name: String,
        result: AgentToolResult,
        is_error: bool,
    },
    // Other variants omitted in this excerpt.
}
```

### 4.3 `match`, `if let`, `let else` and `matches!`

Use `match` when every alternative matters. Matches are exhaustive: adding an
enum variant causes unmatched call sites to fail compilation.

```rust
let label = match reason {
    StopReason::Stop => "finished",
    StopReason::ToolUse => "needs tools",
    StopReason::Error | StopReason::Aborted => "stopped unsuccessfully",
    _ => "not a final answer",
};
```

The `_` wildcard covers everything not listed. Prefer explicit arms when a new
variant should force a design review; use `_` when ignoring the rest is truly
correct.

Other forms have different purposes:

```rust
// Borrow fields from one struct-like variant; ignore unrelated variants.
if let AgentEvent::ToolExecutionEnd { tool_name, .. } = &event {
    println!("tool: {tool_name}");
}

// A Boolean test, often clearer than a one-arm match.
let terminal = matches!(reason, StopReason::Stop | StopReason::ToolUse);

// Early exit when the pattern does not match (stable modern Rust syntax).
let Some(api_key) = options.api_key.as_deref() else {
    return Err("missing API key".to_string());
};
```

`..` means “ignore the remaining fields”; `|` combines patterns; `&event`
borrows instead of moving the event.

**Reading exercise:** find `AgentEvent::tag`. Explain why its return type can be
`&'static str`, and what happens if someone adds a variant without updating
the `match`.

---

## 5. Ownership, borrowing and lifetimes

Ownership is Rust's way of managing resource lifetimes without a garbage
collector. Learn the rules as a small set, not as magic:

1. Every value has an owner.
2. Assignment or passing by value normally **moves** a non-`Copy` value.
3. When the owner goes out of scope, the value is dropped.
4. You may have many shared references `&T`, or one exclusive reference
   `&mut T`, but not incompatible active combinations.
5. References must never outlive the value they point to.

### 5.1 Move, copy, clone and borrow

```rust
let a = String::from("hello");
let b = a;
// println!("{a}"); // ERROR: `a` was moved into `b`.
println!("{b}");
```

`String` owns heap data, so copying its pointer and length would create two
owners and a double free. Rust moves it instead. Small scalar types such as
integers, `bool`, `char`, and many fieldless enums implement `Copy` and behave
differently.

Choose among these fixes based on meaning, not on which silences the compiler
fastest:

```rust
fn print_length(value: &String) -> usize {
    value.len()
}

let original = String::from("hello");
let len = print_length(&original); // Borrow: original remains usable.
let copy = original.clone();       // Explicit independent deep clone.
assert_eq!(len, copy.len());
assert_eq!(original, "hello");
```

In real APIs, prefer `&str` over `&String` for a read-only text argument:

```rust
fn print_length_better(value: &str) -> usize {
    value.len()
}
```

It accepts both `&String` (through deref coercion) and string literals.

| Syntax | Meaning | Typical use |
|---|---|---|
| `value: T` | Take ownership | Store or transform a value |
| `value: &T` | Shared borrow | Read without consuming |
| `value: &mut T` | Exclusive borrow | Mutate without transferring ownership |
| `self` | Consume the receiver | One-shot operations |
| `&self` | Borrow the receiver | Queries |
| `&mut self` | Mutably borrow the receiver | State updates |
| `.clone()` | Produce a new value according to `Clone` | Often a deep, explicit copy |
| `Arc<T>` | Atomically reference-counted shared ownership | Shared state across tasks/threads |

`Arc` is not a universal clone replacement and does not make mutation safe by
itself. `Arc<Mutex<T>>` combines shared ownership with interior mutability;
Tack uses this in several runtime boundaries.

### 5.2 Why `EventSender::end` takes `self`

In `tack-ai/src/stream.rs`:

```rust
pub fn end(mut self, result: R) {
    if let Some(tx) = self.result.take() {
        let _ = tx.send(result);
    }
}
```

Taking `self` by value **consumes** the sender. After calling `end`, the caller
cannot accidentally use that sender again. `Option::take` replaces the stored
`Some(sender)` with `None` and moves out the old value. This is ownership used
as a state-machine guarantee, not merely memory bookkeeping.

Likewise, `EventStream::result(self)` consumes the stream while awaiting its
one-shot final result. Before calling it, code commonly uses
`stream.next().await`, which only needs `&mut self`.

### 5.3 Lifetimes describe borrowed relationships

Most beginner code does not need explicit lifetime annotations. In
`tack-session/src/entry.rs`, this method returns a borrow tied to `self`:

```rust
pub fn parent_id(&self) -> Option<&str> {
    match self {
        SessionEntry::Message { parent_id, .. }
        | SessionEntry::ModelChange { parent_id, .. }
        // Other variants omitted.
        => parent_id.as_deref(),
    }
}
```

The simplified excerpt omits arms, so do not paste it over the real method.
Its full signature is equivalent to:

```rust
fn parent_id<'a>(&'a self) -> Option<&'a str>;
```

The returned string slice cannot outlive the `SessionEntry` that owns its
`String`. This is a **lifetime relationship**, not a request to keep values
alive manually and not necessarily the same as the variable's lexical scope.

A common lifetime error occurs here:

```rust
fn dangling() -> &String {
    let value = String::from("hello");
    &value // ERROR: `value` is dropped at the end of the function.
}
```

Return `String` to transfer ownership, or borrow from an argument that outlives
the call.

### 5.4 Mutation and iterators

```rust
let mut names = vec![String::from("read"), String::from("edit")];
names.push(String::from("write"));

for name in &names {          // Borrow each String.
    println!("{name}");
}

names[0].push_str("_file");   // Mutable indexing after the shared loop ends.

for name in names {           // Consume the Vec and own each String.
    println!("{name}");
}
// `names` is moved and cannot be used here.
```

As a rule: `iter()` yields `&T`, `iter_mut()` yields `&mut T`, and `into_iter()`
on an owned collection yields `T`. Method-call loop forms often hide
`into_iter()` in the last case.

### 5.5 Common borrow-checker diagnostics

| Error | What it usually means | First design question |
|---|---|---|
| E0382: use of moved value | A non-`Copy` value was consumed | Should the API borrow, clone, or consume? |
| E0502 / E0506 | Shared and mutable borrows overlap, or a borrowed value moves | Can you shorten a borrow's scope? |
| E0106: missing lifetime | Returned/output references have an ambiguous source | Which input owns the returned data? |
| E0597: does not live long enough | A referent dies before its reference | Return ownership or restructure scopes |
| E0277: trait bound not satisfied | A type lacks `Clone`, `Debug`, `Send`, etc. | Implement/derive it, or change the bound/design |
| E0308: mismatched types | For example `String` versus `&str` | Inspect the exact expected and found types |

Do not add `.clone()`, `'static`, `Arc`, or `unsafe` reflexively. First draw
who owns the value and who only observes it. Workspace code denies unsafe Rust.

---

## 6. Model absence and failure with `Option` and `Result`

Rust has no ordinary `null`. Absence and failure are types that callers must
handle.

### 6.1 `Option<T>`: a value may be absent

```rust
pub enum Option<T> {
    Some(T),
    None,
}
```

In `tack-tools/src/read.rs`, image detection uses `?` with `Option`:

```rust
fn detect_image_mime_type(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    IMAGE_MIME_TYPES
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|(_, m)| *m)
}
```

Read `path.extension()?` as “continue with the extension, or return `None`
from this function now.” The chained `to_str()?` handles non-UTF-8 extensions
similarly. The return MIME string is `&'static str` because it comes from a
string literal table, not from `path`.

Useful adapters:

| Expression | Result |
|---|---|
| `opt.map(f)` | Transform `Some` contents; preserve `None` |
| `opt.and_then(f)` | Chain a function that itself returns `Option` |
| `opt.as_deref()` | For example `Option<String>` → `Option<&str>` |
| `opt.unwrap_or(default)` | Use an eager default |
| `opt.unwrap_or_else(f)` | Compute a default only for `None` |
| `opt.ok_or_else(|| err)` | Convert to `Result` with a lazy error |
| `opt?` | Return early with `None` in an `Option`-returning function |

Avoid `unwrap()` as a substitute for designing absence. Production Clippy
configuration denies it; tests may allow it for concise fixtures.

### 6.2 `Result<T, E>`: an operation may fail

```rust
fn parse_positive(input: &str) -> Result<u32, String> {
    let n = input
        .parse::<u32>()
        .map_err(|error| format!("invalid integer {input:?}: {error}"))?;
    if n == 0 {
        return Err("expected a positive integer".to_string());
    }
    Ok(n)
}
```

`?` returns the error early and can convert it with `From` when the function's
error type supports that conversion. `map_err` adds context or translates one
error type to another. The success path still ends in `Ok(n)`.

Tack uses errors at several layers:

- `std::io::Result<T>` for focused I/O functions;
- a structured `SessionError` enum with `thiserror` in session management;
- `anyhow::Result<T>` plus `.context(...)` near the application boundary;
- `Result<AgentToolResult, String>` at the tool contract;
- **in-band provider failures** as `AssistantMessageEvent::Error` and a final
  message with `StopReason::Error`, rather than throwing an exception through
  the stream.

A simplified `thiserror` example from `tack-session/src/manager.rs` is:

```rust
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("entry not found: {0}")]
    EntryNotFound(String),
}
```

`#[from]` enables `?` to turn an I/O error into `SessionError::Io`. The enum
keeps failure categories machine-matchable, unlike formatting everything into
a string immediately.

### 6.3 Panic is not normal error handling

`panic!`, indexing past a collection, and `unwrap()`/`expect()` can panic. Use
`Result` for expected runtime failures such as missing files or invalid input.
An `expect` can be appropriate for a documented internal invariant whose
violation is a programmer bug. For example, `EventStream::result` documents
that every producer must supply a terminal result.

`Option::transpose` is also worth recognizing:

```rust
let parsed: Option<Result<u32, _>> = Some("42".parse::<u32>());
let flattened: Result<Option<u32>, _> = parsed.transpose();
```

It converts `Option<Result<T, E>>` into `Result<Option<T>, E>`. Tack uses this
when optional input must be parsed only when present.

---

## 7. Collections, iterators, closures and UTF-8

### 7.1 Choose a collection by access pattern

| Collection | Use |
|---|---|
| `Vec<T>` | Ordered sequence, push and indexed access |
| `HashMap<K, V>` | Fast key lookup without ordering |
| `HashSet<T>` | Membership and duplicate detection |
| `BTreeMap<K, V>` | Key lookup with deterministic sorted iteration |
| `&[T]` | Borrowed read-only sequence view |

`build_session_path` in `tack-session/src/context.rs` combines these ideas.
Its beginning is:

```rust
pub fn build_session_path(
    entries: &[SessionEntry],
    leaf_id: Option<&str>,
) -> Vec<SessionEntry> {
    let by_id: HashMap<&str, &SessionEntry> =
        entries.iter().map(|e| (e.id(), e)).collect();

    let leaf = match leaf_id {
        Some(id) => by_id.get(id).copied().or_else(|| entries.last()),
        None => entries.last(),
    };
    let Some(leaf) = leaf else { return Vec::new() };
    // Walk parents, clone entries into an owned path, then reverse it.
    // ...
}
```

Analyze the types:

- The input is borrowed; the output owns cloned `SessionEntry` values.
- The map keys and values borrow from `entries`; the map cannot outlive them.
- `|e| (e.id(), e)` is a closure producing a key-value tuple.
- `collect()` uses the requested `HashMap` type to choose its implementation.
- `HashMap::get` returns `Option<&&SessionEntry>` here; `.copied()` copies the
  outer reference to obtain `Option<&SessionEntry>` (it does not deep-clone the
  entry).
- `.or_else(|| entries.last())` computes a fallback only if needed.

The real function also uses `while let Some(parent_id) = ...`, a `HashSet` to
stop parent cycles, `push`, and `reverse`. It is a good second-pass reading
exercise after you understand the basics.

### 7.2 Iterator adapters are typed pipelines

`AssistantMessage::tool_calls` in `tack-ai/src/types.rs` returns an iterator:

```rust
pub fn tool_calls(&self) -> impl Iterator<Item = (&str, &str, &Value)> {
    self.content.iter().filter_map(|b| match b {
        ContentBlock::ToolCall { id, name, arguments, .. } => {
            Some((id.as_str(), name.as_str(), arguments))
        }
        _ => None,
    })
}
```

`filter_map` both selects and transforms blocks. `impl Iterator<Item = ...>`
means “some concrete iterator type with these item types”; callers can consume
it without naming the complex adapter type. All returned borrows are tied to
`&self`.

Common consumers:

```rust
let count = message.tool_calls().count();
let names: Vec<&str> = message.tool_calls().map(|(_, name, _)| name).collect();
let has_read = message.tool_calls().any(|(_, name, _)| name == "read");
```

Do not call an adapter and assume work happened: `map` and `filter` are lazy;
`collect`, `count`, `any`, and `for` loops drive execution.

### 7.3 Rust strings are UTF-8 bytes, not character arrays

```rust
let text = "中a";
assert_eq!(text.len(), 4);          // Bytes: 3 + 1.
assert_eq!(text.chars().count(), 2); // Unicode scalar values.
```

You cannot safely slice a `&str` at an arbitrary byte index. Tack's
`truncate_str_to_bytes_from_end` uses `is_char_boundary` specifically to avoid
creating invalid UTF-8. `chars().count()` is not always the same as visible
user-perceived characters (grapheme clusters), so choose the metric required
by the behavior rather than calling one universally “character length.”

---

## 8. Generics, traits and dynamic dispatch

### 8.1 Generics reuse structure without erasing types

`EventStream<T, R>` in `tack-ai/src/stream.rs` has two type parameters:

```rust
pub struct EventStream<T, R> {
    rx: EventRx<T>,
    result: oneshot::Receiver<R>,
}

pub fn event_stream<T, R>() -> (EventSender<T, R>, EventStream<T, R>) {
    // Construct channels and return both halves.
    // ...
}
```

`T` is the incremental event type and `R` is the final result type. A type
alias makes the provider contract easier to read:

```rust
pub type AssistantMessageEventStream =
    EventStream<AssistantMessageEvent, AssistantMessage>;
```

Generic functions such as `AgentToolResult::text(text: impl Into<String>)`
accept anything convertible into `String`. `impl Trait` in an argument is a
convenient trait bound; it does not mean the argument is dynamically typed.

### 8.2 Traits define shared behavior

A simplified view of `AgentTool` is:

```rust
#[async_trait]
pub trait AgentTool: Send + Sync {
    fn name(&self) -> &'static str;
    fn label(&self) -> &str;
    fn description(&self) -> &str;
    fn parameters_schema(&self) -> Value;

    fn execution_mode(&self) -> ToolExecutionMode {
        ToolExecutionMode::Parallel
    }

    async fn execute(
        &self,
        tool_call_id: &str,
        params: Value,
        cancel: CancellationToken,
        on_update: &(dyn Fn(AgentToolResult) + Send + Sync),
    ) -> Result<AgentToolResult, String>;
}
```

Required methods have no body; `execution_mode` has a default implementation.
A concrete tool implements the trait with `impl AgentTool for ReadTool`.
`Send + Sync` are auto-trait bounds needed for the concurrency boundaries used
by the application; they are not methods you normally implement manually.

Traits also make tests replace infrastructure. `loop_tests.rs` defines a
`ScriptedProvider` implementing `Provider`, and `MockTool` implementing
`AgentTool`, so agent-loop tests need no live model or filesystem command.

### 8.3 Static dispatch versus trait objects

Compare these signatures from the repository:

```rust
pub fn tool_definition(tool: &dyn AgentTool) -> tack_ai::ToolDefinition;
pub fn provider_for(model: &Model) -> Option<Arc<dyn Provider>>;
```

`dyn AgentTool` and `dyn Provider` are **trait objects**. They let one
collection or configuration hold different concrete implementations behind a
common interface:

```rust
Vec<Arc<dyn AgentTool>>
Arc<dyn Provider>
```

| Form | Dispatch | Useful when |
|---|---|---|
| `T: Trait`, generic | Usually static; concrete type known to compiler | Maximum type information and optimization |
| `impl Trait` argument | Generic shorthand | Accepting many concrete types |
| `impl Trait` return | One concrete, hidden return type per function | Returning iterator/future adapters |
| `&dyn Trait` | Dynamic | Heterogeneous borrowed implementations |
| `Arc<dyn Trait>` | Dynamic plus shared ownership | Long-lived shared providers/tools |

`dyn` is not “less safe”; it has a vtable call and object-safety rules. The
provider trait's `complete` method shows an explicit boxed future:

```rust
std::pin::Pin<Box<dyn Future<Output = AssistantMessage> + Send + 'a>>
```

You do not need to memorize that type immediately. First understand that it
erases a future's concrete type while preserving its output, `Send` bound and
lifetime. `async_trait` performs related boxing for async trait methods.

**Small local exercise:** outside the repository, define a `Summary` trait with
`fn summary(&self) -> String`, implement it for two structs, put
`Box<dyn Summary>` values in a vector, and print each summary. Then change the
vector to one generic function `fn print_summary(value: &impl Summary)` and
observe that a single heterogeneous vector no longer fits that approach.

---

## 9. Modules, visibility and navigating the codebase

Each package's library root is `src/lib.rs`; its binary root is `src/main.rs`.
In `tack-ai/src/lib.rs`:

```rust
pub mod provider;
pub mod stream;
pub mod types;

pub use provider::{Provider, StreamOptions};
pub use stream::{AssistantMessageEvent, EventStream, event_stream};
pub use types::*;
```

- `mod types;` declares a private module.
- `pub mod types;` makes the module path publicly reachable.
- `pub use` re-exports selected items at the crate root.
- `pub(crate)` exposes an item within the current crate only.
- An item without `pub` is private to its module and descendants, subject to
  Rust's normal visibility rules.

Inside a crate, `crate::types::...` starts at that crate root. `super::...`
moves up one module. Another package uses its crate name, such as
`tack_ai::Model`; Rust converts the package hyphen to an underscore in code.

Do not assume a longer `pub use` list is better design. Re-exports form a
convenient public vocabulary, but Tack's internal Rust crate APIs do not carry
a stable semver promise; external compatibility applies to documented binary,
session and protocol surfaces.

### A repeatable symbol-reading workflow

For “how does a read tool call reach the agent loop?”:

```sh
rg -n "trait AgentTool|impl AgentTool for ReadTool" crates
rg -n "execute_tool_calls|AgentToolResult" crates/tack-agent-core
rg -n "ToolExecution(Start|End)" crates/tack-app crates/tack-agent-core
```

Then use go-to-definition and find-references for precise navigation. Read in
this order:

1. the function signature and doc comment;
2. input and output types;
3. early returns and error paths;
4. the main success path;
5. direct tests;
6. callers, to understand why the API is shaped that way.

Avoid reading an entire large file just to locate one symbol. Search first,
then read a focused range.

---

## 10. Serde: typed Rust values and stable external data

Serde derives translate structs and enums to and from formats such as JSON.
Tack also uses Schemars to expose tool parameter schemas.

### 10.1 Field and enum representations

Common attributes in Tack include:

```rust
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamOptionsData {
    pub max_tokens: Option<u32>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "role")]
pub enum Message {
    User(UserMessage),
    Assistant(AssistantMessage),
}
```

The first type is illustrative; the enum reflects `tack-ai/src/types.rs`.
Actual types commonly combine:

- `#[serde(rename = "parentId")]`: exact external field name;
- `#[serde(rename_all = "camelCase")]`: systematic field/variant naming;
- `#[serde(skip_serializing_if = "Option::is_none")]`: omit absent optional
  fields;
- `#[serde(default)]`: tolerate a missing field during deserialization;
- `#[serde(tag = "type")]` or `tag = "role"`: internally tagged enums;
- `#[serde(untagged)]`: infer a variant from shape rather than a tag.

Changing one attribute can change the persisted or wire format even when the
Rust field types look unchanged.

### 10.2 Compatibility is a hard constraint

New sessions use transactional JSONL v4 by default. Legacy v3 writing remains
available as an explicit compatibility path, and v1–v4 read/migration support
is permanent. `SessionEntry` and related types sit alongside this storage
machinery; do not assume all session files have one historical shape.

Before changing any serialized type, CLI flag, RPC/ACP payload or protocol:

1. read [compatibility.md](compatibility.md);
2. find existing round-trip, fixture and migration tests;
3. design an additive change or a migration path;
4. update the normative protocol/compatibility documentation;
5. test old data as well as new data.

For a first Rust exercise, add tests around existing serialization instead of
changing it:

```sh
cargo test -p tack-session context_edit_json_shape_matches_upstream
```

A useful round-trip test has the shape:

```rust
let encoded = serde_json::to_value(&value)?;
let decoded: ExpectedType = serde_json::from_value(encoded)?;
assert_eq!(decoded, value);
```

Use the actual test's error strategy and fixture types; this snippet is a
pattern, not a request to add a public dependency or alter production data.

---

## 11. Async Rust and Tack's event stream

### 11.1 `async` creates a future; `.await` drives it

An `async fn` does not simply start a new operating-system thread. Calling it
produces a `Future`; an executor polls that future, and `.await` yields when
work cannot make progress yet.

Tack builds a multi-thread Tokio runtime explicitly in
`tack-app/src/main.rs`, then runs `async_main`. Library code generally avoids
creating its own global runtime.

```rust
async fn load_text(path: &std::path::Path) -> std::io::Result<String> {
    tokio::fs::read_to_string(path).await
}
```

The `?`-like early-return lesson still applies: `.await` waits for a result;
it does not automatically handle `Result::Err`. If the future returns
`io::Result<String>`, use `tokio::fs::read_to_string(path).await?` when the
caller should propagate failure.

### 11.2 Two channels, two jobs

`EventStream<T, R>` combines:

- a Tokio **mpsc** channel for zero or more incremental `T` events;
- a Tokio **oneshot** channel for exactly one final `R` result.

```text
producer task                         consumer
    | push(event) ------------------> | next().await -> Some(event)
    | push(event) ------------------> | next().await -> Some(event)
    | end(result) ------------------> | next().await -> None
                                      | result().await -> R
```

Provider streams use an unbounded event receiver; the agent loop uses a
bounded receiver and backpressure/coalescing so a stalled UI cannot accumulate
unbounded partial-message clones. Bounded versus unbounded is a memory and
backpressure decision, not just an API detail.

The provider contract is that request/runtime failures are also stream data:

```text
AssistantMessageEvent::Error
+ final AssistantMessage { stop_reason: StopReason::Error, ... }
```

Every producer must terminate with `Done`/`Error` and supply the final result.
This invariant lets consumers finish deterministically instead of hanging.

### 11.3 A real async test you can add locally

As an optional learning exercise, temporarily add this module to the bottom of
`crates/tack-ai/src/stream.rs`. It tests only local channels and does not use
the network:

```rust
#[cfg(test)]
mod stream_tour_tests {
    use super::*;

    #[tokio::test]
    async fn stream_tour_delivers_events_then_one_result() {
        let (sender, mut stream) = event_stream::<&str, usize>();

        assert!(sender.push("first"));
        assert!(sender.push("second"));
        sender.end(2);

        assert_eq!(stream.next().await, Some("first"));
        assert_eq!(stream.next().await, Some("second"));
        assert_eq!(stream.next().await, None);
        assert_eq!(stream.result().await, 2);
    }
}
```

Run:

```sh
cargo test -p tack-ai --lib stream_tour_delivers_events_then_one_result
```

Why the order works: `end(self)` consumes and drops the sender after sending
the final one-shot value. Dropping the event sender closes the event channel,
but already queued events remain available before `next()` returns `None`.
If the test is useful, it can remain as a focused test-only contribution; do
not also change stream production behavior as part of the same beginner PR.

### 11.4 Tasks, ownership and cancellation

You will often see:

```rust
tokio::spawn(async move {
    // Work owning captured values.
});
```

The `move` keyword transfers captured values into the async block, which is
usually necessary for a spawned task with a `'static` lifetime. Values shared
between tasks commonly use `Arc`; mutable state needs an appropriate
synchronization design.

`CancellationToken` represents cooperative cancellation. A token does not
magically stop arbitrary code: streaming loops, sleeps and process wrappers
must observe it. Tack uses one per prompt turn and separately supports retry
scope cancellation.

Be careful with locks across `.await`: holding a synchronous mutex guard over
a suspension point can serialize work unexpectedly or create `Send` problems.
Inspect how the real code scopes guards before awaiting rather than copying a
lock pattern blindly.

---

## 12. Testing: the fastest safe way to learn the project

### 12.1 Test targets

| Kind | Typical location | Purpose |
|---|---|---|
| Unit test | `#[cfg(test)] mod tests` inside `src/*.rs` | Private helpers and focused logic |
| Integration test | `crates/<package>/tests/*.rs` | Public API and multi-component behavior |
| Async test | `#[tokio::test]` | Futures, channels and the agent loop |
| Fixture/replay test | `tests/` plus checked-in data | Provider/protocol behavior without a live service |
| Property test | `proptest` modules | Invariants over generated inputs |

`#[cfg(test)]` includes code only for test compilation. `use super::*` imports
items from the parent module. `#[test]` registers a synchronous test;
`#[tokio::test]` supplies a Tokio runtime for an async test.

Run focused tests first:

```sh
# One unit test by substring.
cargo test -p tack-tools --lib no_truncation_needed

# One session-context unit test.
cargo test -p tack-session --lib path_walks_leaf_to_root

# One integration test in one named test target.
cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use

# One package's library tests.
cargo test -p tack-tools --lib

# Show names without running tests.
cargo test -p tack-agent-core --test loop_tests -- --list

# Show println!/dbg! output from tests.
cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
```

The text before `--` selects package/target/filter; test-harness flags go after
`--`. A filter is normally a substring, not a shell glob.

### 12.2 Your first change: add a test only

Open `crates/tack-tools/src/truncate.rs`, locate its existing `mod tests`, and
add this test near the other line-counting/truncation tests:

```rust
#[test]
fn count_lines_learning_cases() {
    let cases = [
        ("", 0),
        ("a", 1),
        ("a\n", 1),
        ("a\nb", 2),
        ("\n", 1),
        ("\n\n", 2),
    ];

    for (input, expected) in cases {
        assert_eq!(count_lines(input), expected, "input={input:?}");
    }
}
```

Run it:

```sh
cargo test -p tack-tools --lib count_lines_learning_cases
```

Then deliberately change one expected `2` to `3` and rerun. Observe:

- the test name;
- left and right assertion values;
- your custom `input=...` context;
- the source location.

Restore the correct expectation and rerun to get green. Finally run all
`tack-tools` library tests to detect interactions:

```sh
cargo test -p tack-tools --lib
```

This is the complete red → green → regression-check loop without modifying
production behavior. A focused test-only change like this is a good first
commit; it does not need a new tool, provider, protocol or settings key.

### 12.3 Assertions and fixtures

- `assert!(condition)` checks a Boolean.
- `assert_eq!(left, right)` compares values and prints both on failure.
- `assert_ne!` checks inequality.
- Add a final custom message when the failing input is not otherwise obvious.
- Use `tempfile` for filesystem tests rather than writing into the repository.
- Use deterministic fixtures and mock providers; tests must not hit the
  network or require personal credentials.

The mock provider in `tack-agent-core/tests/loop_tests.rs` is stateful: it
stores a queue of scripted assistant messages. That matters because an agent
can keep asking for another response after a tool call. A mock that always
returns the same tool call can create an infinite agent loop instead of a
useful test.

### 12.4 Read `multi_turn_tool_use` as a complete scenario

In `crates/tack-agent-core/tests/loop_tests.rs`, follow:

1. `ScriptedProvider::with_scripts` prepares a tool-call response followed by
   a final text response.
2. `MockTool` records calls and returns `AgentToolResult`.
3. `agent_loop(...)` receives prompts, context, configuration and cancellation.
4. `collect_events` consumes incremental events and then the final result.
5. Assertions check the mock's calls, emitted event tags and new messages.

This one test connects traits, structs/enums, ownership, `Arc<Mutex<_>>`,
async, channels and iterators. Revisit it after each chapter; it will become
more readable every time.

---

## 13. A larger practice task: a read-only text-statistics tool

Do this only after the test-only exercise is green. Keep the first version
local and unregistered so it cannot change the model-visible tool surface.

### Goal

Design a `TextStatsTool` that accepts text and returns line, byte and Unicode
scalar-value counts. No filesystem, shell, HTTP or model call is needed.

### Design before coding

1. Define `TextStatsParams` with `text: String`, deriving `Deserialize` and
   `schemars::JsonSchema`.
2. Implement `AgentTool` using `ReadTool` and `MockTool` as references.
3. In `parameters_schema`, reuse the package's schema helper pattern.
4. In `execute`, deserialize `params` with `serde_json::from_value` and use
   `map_err` to return a clear `Err(String)` for invalid input.
5. Compute:
   - lines with the same semantics as `count_lines`;
   - bytes with `text.len()`;
   - scalar values with `text.chars().count()`.
6. Return `AgentToolResult::text(...)` with deterministic formatting.
7. Test empty text, ASCII, trailing newline and CJK text.

Questions to answer before registration:

- Should execution be `Parallel`? (It mutates no shared state, so the default
  is appropriate.)
- Which text is owned and which is borrowed?
- Does `.len()` count bytes or characters?
- How is malformed JSON converted into an error tool result?
- Does the cancellation token need polling for small in-memory input? For a
  future large-input version, where would cooperative checks belong?

Only after the standalone tool tests pass should you consider registration in
`tack-tools/src/lib.rs`. Registration changes the tools advertised to models
and may also require app rendering, documentation, compatibility review and
broader tests. It is a product change, not merely a Rust syntax exercise.

---

## 14. Debugging without fighting the compiler

### 14.1 Read diagnostics top-down

1. Run `cargo check -p <package>` for fast feedback.
2. Start with the **first** primary error; later errors may be cascading.
3. Read “expected” and “found” types exactly.
4. Follow the numbered source labels and suggested help, but understand before
   applying a suggestion.
5. If a method is missing, check imports and trait scope: many methods become
   available only after `use some_crate::SomeTrait;`.

Examples:

```text
error[E0382]: borrow of moved value
→ find where ownership moved; do not just clone every intermediate value.

error[E0599]: no method named `...` found
→ check the receiver type, module visibility, imports and enabled features.

error[E0308]: mismatched types: expected `String`, found `&str`
→ choose `.to_string()`/`.into()` for ownership or change the API to borrow.

error: future cannot be sent between threads safely
→ inspect captured types and guards/references held across `.await`.
```

### 14.2 Inspect values

`dbg!` prints file, line, expression and value to stderr and returns the value:

```rust
let n = dbg!(count_lines("a\nb"));
assert_eq!(n, 2);
```

Use `cargo test ... -- --nocapture` when test output is captured. For regular
application diagnostics, use the existing `tracing` infrastructure rather than
leaving random prints in library code. `RUST_LOG` configures application log
filtering; `RUST_BACKTRACE=1` enables panic backtraces:

```sh
RUST_BACKTRACE=1 cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
RUST_LOG=tack_agent_core=debug cargo run -p tack-app -- --help
```

The second command proves logging initialization without making a model call;
provider-level logging requires a configured model and is not needed for these
exercises. On PowerShell, set environment variables with PowerShell syntax
instead of copying the POSIX `NAME=value command` form.

### 14.3 When tests behave differently from production

Check:

- working directory and environment variables;
- enabled Cargo features and selected target;
- test parallelism and shared global state;
- whether a mock returns a terminal event/result;
- whether an async test waits on a channel whose sender never closes;
- whether a test accidentally depends on a local CLI, credentials or network.

Use timeouts around potentially hanging async operations in new tests. Never
“fix” a hanging mock by allowing a real provider request.

---

## 15. The Tack quality and contribution workflow

### 15.1 Format and lint the change

```sh
# Apply standard formatting.
cargo fmt --all

# Check exactly what CI checks for formatting.
cargo fmt --all -- --check

# Focused lint while learning.
cargo clippy -p tack-tools --all-targets -- -D warnings

# Inspect the patch and whitespace errors.
git diff --check
git diff
```

The workspace denies `unsafe_code`, warns on missing `Debug` implementations,
and denies production `clippy::unwrap_used`. Do not add broad lint allowances
just to make a beginner exercise compile. The existing test-module allowance
for `unwrap_used` is intentionally narrower.

### 15.2 Scale verification to the change

| Change | Minimum useful checks |
|---|---|
| One pure helper/test | Focused test, package tests, fmt, package clippy |
| Agent loop/tool behavior | Relevant integration tests plus affected packages |
| Session/protocol data | Old/new fixtures, migration and compatibility tests |
| Platform-specific `cfg` code | Affected platform where possible; CI covers all three |
| Hot path | Matching Criterion benchmark before/after |
| `evals/` content | `evals/selftest.sh` |

Before opening a normal PR, run the CI-equivalent suite from `CONTRIBUTING.md`:

```sh
cargo test --locked --workspace
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
cargo deny check # If cargo-deny is installed; CI enforces it.
```

Tests must remain offline at runtime. Initial dependency resolution/download
is a separate setup step.

### 15.3 Repository conventions that affect Rust changes

- One logical change per PR; use Conventional Commits such as
  `test(tools): cover count_lines edge cases`.
- Record user-notable changes in `CHANGELOG.md`; a test-only learning change
  is usually not user-notable.
- Explain **why** in comments and rustdoc, not merely what the code does.
- Keep settings, hooks, CLI and feature documentation synchronized with code.
- New/changed docs under `docs/` need English canonical and zh-CN versions in
  the same change.
- Do not change a persisted format or wire protocol without the migration and
  compatibility work described in `docs/compatibility.md`.
- Do not bump the pinned toolchain or dependencies casually. Regenerate and
  commit `Cargo.lock` when dependency/workspace-version changes require it.

---

## 16. Guided source-reading path after the tutorial

Use this order, with a question for each stop:

1. **`tack-tools/src/truncate.rs` — `count_lines`, `format_size`,
   `truncate_head`.** Which parameters are borrowed? Where does allocation
   happen? What is tested?
2. **`tack-ai/src/types.rs` — `ContentBlock`, `StopReason`,
   `AssistantMessage`, `Message`.** How do enums model messages more precisely
   than a large struct full of optional fields?
3. **`tack-ai/src/stream.rs` — `EventStream`, `event_stream`, `finish`.**
   Which methods consume ownership? Why are there two channels?
4. **`tack-agent-core/src/tool.rs` — `AgentToolResult`, `AgentTool`,
   `tool_definition`.** Which methods are required, defaulted or async? Why is
   the argument boundary `serde_json::Value`?
5. **`tack-agent-core/src/event.rs` — `AgentEvent`.** Which events must be
   terminal? Which consumer would need each event?
6. **`tack-agent-core/tests/loop_tests.rs` — `ScriptedProvider`, `MockTool`,
   `multi_turn_tool_use`.** How do trait implementations replace live services?
7. **`tack-session/src/context.rs` — `build_session_path`.** Who owns the map,
   path and returned entries? How does cycle detection work?
8. **`tack-agent-core/src/agent_loop.rs` — `agent_loop`, then `run_loop`.**
   Trace one tool-using turn using the test rather than reading every helper.
9. **`tack-app/src/print_mode.rs` — `run_print`.** How are provider, tools,
   agent events and session assembly connected?
10. **`tack-app/src/main.rs` — `main` and `async_main`.** Where is Tokio built,
    and how are CLI modes dispatched?

For deeper context, switch to [onboarding.md](onboarding.md) and
[architecture.md](architecture.md). For session changes, also read
[session-v4-protocol.md](session-v4-protocol.md).

---

## 17. Four-week practice plan and self-check

Adjust the calendar to your available time; do not advance merely because a
week passed.

### Week 1: basic Rust and focused tests

- Complete §§1–4 and the standalone lab.
- Read `format_size`, `count_lines`, `StopReason`, `Message`, `AgentEvent::tag`.
- Add and run `count_lines_learning_cases`.
- Self-check: explain expression returns, `String` versus `&str`, and why a
  `match` must be exhaustive.

### Week 2: ownership, errors and iterators

- Complete §§5–7.
- Trace `build_session_path` types on paper.
- Read `detect_image_mime_type` and one `SessionError` propagation path.
- Self-check: fix a moved-value example by borrowing, then justify one place
  where cloning is actually required.

### Week 3: traits, modules, Serde and async

- Complete §§8–11.
- Implement the small local `Summary` trait exercise.
- Add the local `EventStream` channel test.
- Read `multi_turn_tool_use` end to end.
- Self-check: explain `Arc<dyn Provider>`, `impl Iterator`, mpsc versus
  oneshot, and why provider errors are in-band events.

### Week 4: make and verify a small contribution

- Complete §§12–15.
- Run focused tests, package tests, fmt and clippy.
- Optionally implement `TextStatsTool` locally without registration.
- Open a PR only if the change is useful beyond the exercise; keep it focused.
- Self-check: describe ownership and error flow in your patch without quoting
  the code line by line.

### Final quiz

1. Why can `format_size` accept `usize` but return different formatted strings
   without a `return` keyword?
2. Why is `&str` usually a better read-only argument than `String`?
3. What is the semantic difference between `.clone()` and `Arc::clone()`?
4. When does `?` return `None`, and when does it return `Err`?
5. Why does `EventSender::end(self)` prevent a class of bugs?
6. What does `collect::<Option<Vec<_>>>()?` communicate about a sequence of
   optional conversions?
7. Why can `Vec<Arc<dyn AgentTool>>` contain different tool structs?
8. Why must tests not use a live provider even when credentials are available?
9. Why is changing a Serde attribute potentially a compatibility change?
10. Which commands prove your small change before a full workspace run?

If you can answer those questions using Tack examples, you are ready to learn
by small issues and focused reviews rather than by reading the entire
codebase at once.

---

## Appendix A: Command cheat sheet

```sh
# Environment
rustup show active-toolchain
rustc --version
cargo --version

# Focused development loop
cargo check -p tack-tools
cargo test -p tack-tools --lib count_lines_learning_cases
cargo test -p tack-tools --lib
cargo clippy -p tack-tools --all-targets -- -D warnings
cargo fmt --all

# Navigation / inspection
rg -n "pub trait AgentTool" crates
cargo tree -p tack-agent-core
cargo test -p tack-agent-core --test loop_tests -- --list

# Application without a model call
cargo run -p tack-app -- --help
cargo build -p tack-app
cargo build --profile release-fast -p tack-app

# Full CI-style checks
cargo test --locked --workspace
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

## Appendix B: Answers to selected exercises

- **`AgentEvent::tag` and `&'static str`:** every returned value is a string
  literal embedded in the program for its entire lifetime. An exhaustive match
  means a newly added variant without an arm is a compile error.
- **Moved `String`:** borrowing is best when the caller still owns and needs
  the original; cloning is justified when two independently owned values are
  required; consuming is best for one-shot transformation.
- **`Arc::clone`:** clones a reference-counted handle, not the underlying `T`.
  `value.clone()` on `T` follows `T`'s own `Clone` implementation.
- **Iterator collect:** collecting `Iterator<Item = Option<T>>` into
  `Option<Vec<T>>` succeeds with all values only if every item is `Some`; the
  first `None` makes the result `None`. `?` then propagates that absence in an
  `Option`-returning context.
- **Provider mocks:** deterministic scripted responses make event order and
  error behavior reproducible and keep CI independent of credentials, network
  reliability and changing remote models.

## Appendix C: Official Rust resources

Use these as references alongside the project, not as prerequisites you must
finish before touching Tack:

- [The Rust Programming Language (“the Book”)](https://doc.rust-lang.org/book/)
- [Rust By Example](https://doc.rust-lang.org/rust-by-example/)
- [The Cargo Book](https://doc.rust-lang.org/cargo/)
- [The Rust Reference](https://doc.rust-lang.org/reference/) — precise, but not
  the friendliest first tutorial
- [The async Book](https://rust-lang.github.io/async-book/)
- [Tokio tutorial](https://tokio.rs/tokio/tutorial)
- [Serde documentation](https://serde.rs/)
- [Rust compiler error index](https://doc.rust-lang.org/error_codes/error-index.html)

When the Book and a large project feel disconnected, return to one small Tack
function and one test. That feedback loop is the purpose of this guide.

After completing the exercises, continue with the
[Rust Intermediate Guide](rust-intermediate-guide.md) to study contracts,
decorators, cancellation, migration, property tests and measured changes.
