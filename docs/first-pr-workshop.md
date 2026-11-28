# Tack First-PR Workshop: Three Guided Projects

**English | [简体中文](first-pr-workshop.zh-CN.md)**

This workshop turns the Rust [beginner](rust-learning-guide.md) and
[intermediate](rust-intermediate-guide.md) guides into a repeatable contribution
workflow. It contains two test-only projects and one controlled historical
bug-fix lab. Every example uses the current Tack source and runs without an
LLM API key or live provider.

You will practice:

- choosing a narrow task and stating its contract;
- establishing a green baseline;
- writing focused tests and reading failures;
- making the smallest useful change;
- scaling checks to risk;
- staging only intended files;
- writing a commit and PR description;
- responding to review without expanding scope.

For failures outside these projects, use the companion
[Debugging Guide](debugging-guide.md). Repository rules remain authoritative:
[Contributing](../CONTRIBUTING.md) and [Compatibility](compatibility.md).

> **Important:** Project B is a historical, controlled regression lab. The bug
> is already fixed in current Tack. Do not submit the historical fix again.
> Projects A and C are test-only exercises; submit them only if their added
> coverage is useful and not considered redundant by review.

## 0. Before you start

### 0.1 Required knowledge

You should be able to read a Rust function, add a `#[test]`, run Cargo tests,
and inspect `git diff`. You do not need to understand every crate.

The three projects use:

| Project | File | Skill |
|---|---|---|
| A: format boundaries | `crates/tack-tools/src/truncate.rs` | Unit test, table-driven assertions, first PR |
| B: trailing-newline regression | same file | Historical bug analysis, red → green, minimal fix |
| C: retry-delay cap | `crates/tack-ai/tests/retry_tests.rs` | Integration test, public API, review feedback |

### 0.2 Protect unrelated work

Start by inspecting the workspace:

```sh
git status
git diff --check
```

If there are existing changes, do not reset, restore, stage-all or commit them.
Work on a separate branch/worktree when appropriate, and always stage explicit
paths in this workshop. A clean baseline is easiest:

```sh
# Create a topic branch only after deciding how existing work is protected.
git switch -c test/tools-format-size-boundaries
```

Do not use `git restore`, `git reset --hard`, or broad formatting as a way to
make status look clean. Those commands can destroy someone else's work.

### 0.3 Establish a baseline

Run the smallest relevant existing tests before editing:

```sh
cargo test -p tack-tools --lib no_truncation_needed
cargo test -p tack-ai --test retry_tests retry_delay_is_capped
```

A baseline tells you whether a later failure is related to your change. The
first Cargo invocation may download/compile dependencies; test execution must
not contact a live service.

---

## 1. Project A — Add `format_size` boundary tests

### 1.1 Write the task contract

Read `format_size` in `crates/tack-tools/src/truncate.rs`. The behavior under
test is:

| Input | Expected output | Boundary being protected |
|---|---|---|
| `0` | `"0B"` | Smallest byte count |
| `1023` | `"1023B"` | Last value below KiB transition |
| `1024` | `"1.0KB"` | First KiB value |
| `1536` | `"1.5KB"` | One-decimal formatting |
| `1024 * 1024` | `"1.0MB"` | MiB transition |

The project deliberately uses the function's current units and formatting;
it does not redesign them. Write the task as one sentence:

> Protect `format_size`'s byte/KB/MB transition values and one-decimal output
> with focused table-driven tests.

This is one logical change and does not alter production behavior.

### 1.2 Locate the test seam

`truncate.rs` already has `#[cfg(test)] mod tests` with `use super::*;`. Add the
test inside that module, near the other pure utility tests:

```rust
#[test]
fn format_size_boundaries() {
    let cases = [
        (0, "0B"),
        (1023, "1023B"),
        (1024, "1.0KB"),
        (1536, "1.5KB"),
        (1024 * 1024, "1.0MB"),
    ];

    for (bytes, expected) in cases {
        assert_eq!(format_size(bytes), expected, "bytes={bytes}");
    }
}
```

Why this design:

- the test lives next to the private/public utility it exercises;
- one table documents all transition values;
- the custom message identifies the failing input;
- no filesystem, async runtime or network is needed;
- no production lint allowance is added. The existing test module already has
  the repository's test-only `unwrap_used` allowance, and this test uses no
  unwrap.

### 1.3 Run the focused test

```sh
cargo test -p tack-tools --lib format_size_boundaries
```

Cargo's test filter is a substring. To run exactly one unit test, use its full
module path after `--lib`:

```sh
cargo test -p tack-tools --lib truncate::tests::format_size_boundaries -- --exact
```

Using a short name together with `--exact` can produce `running 0 tests`. That
is a filter mistake, not a passing test; see the
[Debugging Guide](debugging-guide.md#2-test-selection-and-test-output).

### 1.4 Learn to read red output safely

A test-only change on correct production code should pass. To practice reading
a failure, temporarily change the `1536` expectation from `"1.5KB"` to
`"1.4KB"`, rerun, and observe:

- the test path;
- left and right assertion values;
- `bytes=1536` context;
- file and line location.

Restore the correct expectation immediately and rerun until green. This is a
way to learn assertion output, not evidence that the production code was ever
broken.

Do not commit an intentionally wrong expectation.

### 1.5 Scale verification

After the focused test passes:

```sh
cargo test -p tack-tools --lib
cargo fmt --all
cargo fmt --all -- --check
cargo clippy -p tack-tools --all-targets -- -D warnings
git diff --check
git diff
```

Review only the intended test addition. If formatting touched unrelated files,
inspect why rather than blindly staging them.

### 1.6 Stage, commit and describe the PR

Stage the exact file, not every workspace change:

```sh
git status
git add crates/tack-tools/src/truncate.rs
git commit -m "test(tools): cover format_size boundaries"
```

A suitable PR description is:

```markdown
## Summary
Add table-driven coverage for `format_size` byte/KB/MB transitions and
one-decimal formatting.

## Why
These boundaries determine the user-visible size representation. Focused
coverage makes formatting changes easier to review.

## Tests
- `cargo test -p tack-tools --lib format_size_boundaries`
- `cargo test -p tack-tools --lib`
- `cargo clippy -p tack-tools --all-targets -- -D warnings`
- `cargo fmt --all -- --check`

## Compatibility
Test-only change; no production behavior, persisted data or wire format is
modified.
```

### 1.7 Simulated review

**Reviewer:** “Could this duplicate existing truncation tests?”

A good response is not “it passes.” Explain the distinct contract:

> Existing tests focus on truncation budgets and output content. This case
> covers the size-formatting transitions at 1023/1024 and KB/MB plus decimal
> formatting. If you prefer, I can fold it into an existing formatting test to
> keep the module compact.

That response states evidence and accepts a scope-preserving organizational
suggestion.

---

## 2. Project B — Historical trailing-newline bug lab

### 2.1 Read the current regression test first

In `truncate.rs`, find `trailing_newline_at_byte_budget_is_not_truncated`. Its
comment records the old behavior: when all lines fit but the trailing newline
pushed content one byte over the byte budget, the result was incorrectly
marked truncated.

The invariant is:

> A trailing newline that merely terminates an otherwise fully retained line
> is not a separate content line and must not cause a false truncation result.

The test has two halves:

1. exactly 100 content bytes plus `\n`, with `max_bytes = 100`, must be
   untruncated for both head and tail;
2. genuinely over-budget content must still be truncated by bytes.

The second half prevents an overcorrection that simply disables truncation.

Run the current green test:

```sh
cargo test -p tack-tools --lib trailing_newline_at_byte_budget_is_not_truncated
```

### 2.2 Find the protective code

In `truncate_head`, locate:

```rust
if output.len() == lines.len() {
    // Every line was kept: the over-budget byte was the trailing
    // newline (a line terminator, not content). Not a truncation.
    return untruncated(content, max_lines, max_bytes);
}
```

`truncate_tail` has a corresponding guard when no partial line was produced.
The important reasoning is not just “this branch fixes a test”:

- the loop kept every logical line;
- only the trailing terminator could explain crossing the byte budget;
- returning the original input preserves the trailing newline;
- `untruncated` produces consistent metadata;
- a genuinely missing line still follows the normal truncation path.

### 2.3 Controlled red experiment

**Safety conditions:** complete/commit Project A first, ensure there are no
wanted uncommitted changes in `truncate.rs`, and restore the exact block
manually after the experiment. Never use a broad restore command to clean up.

Temporarily remove only the `truncate_head` guard shown above, leaving the
surrounding `if output.len() >= max_lines ...` and `let content_out` intact.
Do not remove the tail guard for this lab.

Run the same test again. It should fail on the `head` assertion with values
similar to:

```text
truncated: true
truncated_by: Some(Lines)
total_lines: 1
total_bytes: 101
output_bytes: 100
```

The important observation is that the output retained all 100 content bytes,
yet metadata claimed truncation and blamed the line limit. The test catches a
semantic error that a simple content-length assertion could miss.

Now restore the exact guard and rerun:

```sh
cargo test -p tack-tools --lib trailing_newline_at_byte_budget_is_not_truncated
```

Finish with:

```sh
cargo test -p tack-tools --lib
git diff -- crates/tack-tools/src/truncate.rs
```

The diff should not contain the controlled removal. Again, **do not submit
this historical fix**: it is already present. The purpose is to practice
isolating a root cause and proving the protective branch with a regression.

### 2.4 How this would look for a new bug

For a real, currently reproducible bug, use the opposite order from the
controlled lab:

1. add a new regression test that expresses the invariant;
2. run it against the unfixed implementation and confirm the intended failure;
3. make the smallest production change;
4. run the focused test, package tests and relevant properties;
5. inspect neighboring negative cases;
6. document why the branch exists if the reason is not obvious.

A real bug-fix PR description should include symptom, root cause, regression
coverage and compatibility impact. “Fixed truncation” alone is not enough for
a reviewer to assess risk.

---

## 3. Project C — Test retry-delay policy through a public API

### 3.1 Choose the correct target

`retry_delay_ms` is tested from `crates/tack-ai/tests/retry_tests.rs`, an
integration-test target. Integration tests import the crate's public API rather
than sitting inside its source module.

The policy contract is:

- attempts are 1-indexed;
- delay grows exponentially from `base_delay_ms`;
- the result is capped by `max_agent_delay_ms`;
- arithmetic saturates instead of overflowing.

Existing `retry_delay_is_capped` already checks the default cap and a custom
cap. Our exercise adds a small ramp where the custom cap is reached on the
third attempt, making the transition especially easy to read.

### 3.2 Add the test without separating a doc comment from its item

Place this test **before** the doc comment for `retry_delay_is_capped`, not
between that comment and its function:

```rust
#[test]
fn retry_delay_custom_cap() {
    let policy = RetryPolicy {
        enabled: true,
        max_retries: 3,
        base_delay_ms: 250,
        max_agent_delay_ms: Some(600),
    };

    assert_eq!(retry_delay_ms(&policy, 1), 250);
    assert_eq!(retry_delay_ms(&policy, 2), 500);
    assert_eq!(retry_delay_ms(&policy, 3), 600);
    assert_eq!(retry_delay_ms(&policy, 30), 600);
}
```

The last case proves that a very large exponent does not produce an overflow
or bypass the cap. No retry sleep is performed: this is a synchronous pure
policy test even though it lives alongside async provider tests.

Run:

```sh
cargo test -p tack-ai --test retry_tests retry_delay_custom_cap
```

For an integration test with top-level functions, this exact form also works:

```sh
cargo test -p tack-ai --test retry_tests retry_delay_custom_cap -- --exact
```

Unlike the unit test in Project A, there is no `module::tests::` prefix in the
integration test's full name.

### 3.3 Verify the whole target and package

```sh
cargo test -p tack-ai --test retry_tests
cargo test -p tack-ai --lib retry_delay_is_capped
cargo fmt --all -- --check
cargo clippy -p tack-ai --all-targets -- -D warnings
git diff --check
git diff
```

The second command may look surprising: `retry_delay_is_capped` is in the
integration target, not `--lib`. It is included here as a deliberate
**negative exercise**. Run it, observe the filter selects no such unit test,
then use the correct target:

```sh
cargo test -p tack-ai --test retry_tests retry_delay_is_capped
```

Always inspect the number of tests executed. Do not report `0 passed; 0 failed`
as verification.

### 3.4 Practice responding to duplication feedback

**Reviewer:** “The existing `retry_delay_is_capped` already covers custom caps.
Can this be a case in that test instead?”

This is reasonable feedback. A focused follow-up would:

1. move the 250/500/600 assertions into the existing test;
2. remove the new standalone test;
3. rerun `cargo test -p tack-ai --test retry_tests retry_delay_is_capped`;
4. keep the change limited to `retry_tests.rs`.

A suitable commit after either organization is:

```sh
git add crates/tack-ai/tests/retry_tests.rs
git commit -m "test(ai): cover custom retry delay cap"
```

The lesson is that review changes can improve structure without changing the
patch's intent. Do not add unrelated retry-classifier edits in the same PR.

---

## 4. The reusable PR workflow

Use this sequence for future tasks.

### 4.1 Frame the task

Write five lines before editing:

```text
Observed behavior:
Expected contract:
Smallest failing case:
Likely source and test seam:
Out of scope:
```

For a feature, replace “smallest failing case” with “smallest useful behavior.”
For a performance task, add the baseline and workload. For storage/protocol,
add the old-data and peer-compatibility requirement.

### 4.2 Prove the baseline and the regression

- Existing tests should pass before your change, or pre-existing failures must
  be recorded precisely.
- A new bug regression test should fail on the unfixed implementation for the
  intended reason.
- A new feature test should fail because behavior is missing, not because the
  fixture cannot compile.
- A test-only addition on already correct code may pass immediately; verify it
  exercises a meaningful boundary and avoid redundant coverage.

### 4.3 Keep the patch narrow

- Prefer the nearest existing helper and test module.
- Do not reformat unrelated modules.
- Do not combine behavior changes with broad renaming.
- Do not introduce a new setting, CLI flag or protocol field just to simplify a
  local exercise.
- Add comments for subtle invariants, not narrations of each statement.

### 4.4 Match checks to risk

| Change | Focused evidence | Broader evidence |
|---|---|---|
| Pure unit test | Named unit test | Package library tests, fmt, package clippy |
| Integration test | Named test in its `--test` target | Whole target/package tests |
| Agent/tool behavior | Scenario regression | Affected package and integration suites |
| Provider parsing | Replay with difficult chunks | Provider tests, retry/cancel scenarios |
| Session/protocol | Old/new fixtures and failures | Migration/compat tests, full workspace |
| `cfg` code | Platform-specific test | Affected OS plus CI |
| Hot path | Correctness and baseline | Matching Criterion before/after |
| `evals/` | Relevant verifier | `evals/selftest.sh` |
| Docs flags/settings/hooks | Relevant docs | `evals/docs-audit/static_check.sh` |

Before a normal PR, follow `CONTRIBUTING.md` for the full CI-equivalent suite.
A tutorial exercise need not run every expensive benchmark unrelated to its
change.

### 4.5 Inspect and stage deliberately

```sh
git status
git diff --check
git diff
# Stage only the intended path(s).
git add crates/tack-tools/src/truncate.rs
# Review staged names before committing.
git status
```

If the repository contains other people's uncommitted work, leave it
unstaged. Never use `git add .` as a shortcut in that situation.

### 4.6 Use a complete PR description

```markdown
## Summary
<One or two sentences: exact behavior or coverage changed.>

## Root cause / motivation
<Why the change is needed; link the issue if applicable.>

## Contract and compatibility
<Invariant preserved or changed. State “none” for no external impact.>

## Tests
<Commands that actually executed tests, not zero-test filters.>
<Platform, migration, fuzz or benchmark evidence when relevant.>

## Out of scope / risks
<What was deliberately not changed and any remaining uncertainty.>
```

For a user-visible behavior change, add the required `CHANGELOG.md` entry. For
docs, keep English and zh-CN files synchronized. Use a Conventional Commit that
matches the actual change.

---

## 5. Review and CI are part of the work

### 5.1 Responding to review

A productive response cycle is:

1. reproduce or clarify the review concern;
2. answer with the contract and evidence;
3. make the smallest follow-up edit;
4. rerun the relevant checks;
5. explain what changed.

Avoid both extremes: arguing only from “tests pass” and making every requested
change without understanding it. Ask for clarification when a suggestion
would alter compatibility or scope.

### 5.2 When CI fails

- Reproduce with the same package/target and command where possible.
- Read the first real failure, not only the final summary.
- Distinguish code failure, docs drift, formatting, dependency policy and
  platform-specific behavior.
- Run `evals/docs-audit/static_check.sh` for docs involving CLI/settings/hooks.
- Run `evals/selftest.sh` after modifying anything under `evals/`.
- For silent Ubuntu CI hangs, preserve logs and read
  [ci-ubuntu-wedge.md](ci-ubuntu-wedge.md); do not cancel a wedged job merely
  to retry blindly.
- Use the [Debugging Guide](debugging-guide.md) for a symptom-oriented process.

### 5.3 Final self-review

Before calling the PR ready, answer:

- Did every listed test actually run one or more tests?
- Did a new regression fail before the fix?
- Is the patch limited to one logical change?
- Are unrelated workspace files unstaged?
- Are error, cancellation and compatibility impacts considered?
- Are docs and CHANGELOG updated only as required?
- Can you explain why each changed line exists?

If yes, you have completed the engineering loop—not just written Rust that
compiles.

---

## 6. Next assignments

After these projects, choose one task from each level:

1. **Coverage:** add a non-redundant boundary case to a pure parser or utility.
2. **Composition:** complete the `RecordingProvider` capstone in the
   [intermediate guide](rust-intermediate-guide.md#10-capstone-write-a-transparent-provider-decorator-in-tests).
3. **Bug fix:** reproduce a current issue at the narrowest seam, add a failing
   regression and make one focused fix.
4. **Feature:** design the smallest useful behavior with tests, docs and a
   compatibility statement before implementing it.
5. **Review:** review your own or a small existing PR using the contract,
   failure-path and evidence checklists above.

Do not begin with session-format redesign, sandbox changes or a full agent-loop
rewrite. Those require more context and review experience, not merely more
Rust syntax.

## Appendix: Workshop command map

```sh
# Baseline
cargo test -p tack-tools --lib no_truncation_needed
cargo test -p tack-ai --test retry_tests retry_delay_is_capped

# Project A
cargo test -p tack-tools --lib format_size_boundaries
cargo test -p tack-tools --lib truncate::tests::format_size_boundaries -- --exact
cargo test -p tack-tools --lib

# Project B (already fixed; read and controlled lab only)
cargo test -p tack-tools --lib trailing_newline_at_byte_budget_is_not_truncated

# Project C
cargo test -p tack-ai --test retry_tests retry_delay_custom_cap
cargo test -p tack-ai --test retry_tests retry_delay_is_capped
cargo test -p tack-ai --test retry_tests

# Quality and review
cargo fmt --all -- --check
cargo clippy -p tack-tools --all-targets -- -D warnings
cargo clippy -p tack-ai --all-targets -- -D warnings
git diff --check
git diff
git status
```

Continue to [Debugging Guide](debugging-guide.md) whenever the result is not
the one predicted by the task contract.
