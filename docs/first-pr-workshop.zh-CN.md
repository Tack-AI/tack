# Tack 首个 PR 实战工作坊：三个引导项目

**[English](first-pr-workshop.md) | 简体中文**

本工作坊把 Rust [新手教程](rust-learning-guide.zh-CN.md)和[进阶教程](rust-intermediate-guide.zh-CN.md)转化为可重复的贡献流程，包含两个 test-only 项目和一个受控的历史 bug 修复实验。所有示例都使用当前 Tack 源码，不需要 LLM API Key 或真实 provider。

你将练习：

- 选择边界窄的任务并陈述契约；
- 建立绿色 baseline；
- 编写聚焦测试并阅读失败输出；
- 做出最小而有用的修改；
- 按风险扩大检查范围；
- 只暂存目标文件；
- 编写 commit 和 PR 描述；
- 回应 review，同时避免扩大范围。

遇到这些项目之外的失败，请使用配套的[《Tack 调试与故障定位手册》](debugging-guide.zh-CN.md)。仓库规则始终以[贡献指南](../CONTRIBUTING.md)和[兼容性政策](compatibility.zh-CN.md)为准。

> **重要：**项目 B 是受控的历史回归实验，该 bug 在当前 Tack 中已经修复，不要再次提交历史修复。项目 A 和 C 是 test-only 练习；只有新增覆盖确实有用、且 review 不认为重复时才适合提交。

## 0. 开始之前

### 0.1 所需基础

你应该能阅读 Rust 函数、添加 `#[test]`、运行 Cargo 测试并查看 `git diff`，不需要理解每个 crate。

三个项目分别使用：

| 项目 | 文件 | 能力 |
|---|---|---|
| A：格式边界 | `crates/tack-tools/src/truncate.rs` | 单元测试、表驱动断言、首次 PR |
| B：尾随换行回归 | 同上 | 历史 bug 分析、red → green、最小修复 |
| C：retry delay 上限 | `crates/tack-ai/tests/retry_tests.rs` | 集成测试、公共 API、回应 review |

### 0.2 保护无关工作

先检查工作区：

```sh
git status
git diff --check
```

如果已有修改，不要 reset、restore、全量暂存或提交它们。必要时使用独立分支/worktree，并在本工作坊中始终显式暂存路径。最省事的是干净 baseline：

```sh
# 只有在确定现有工作已受保护后，才创建主题分支。
git switch -c test/tools-format-size-boundaries
```

不要用 `git restore`、`git reset --hard` 或大范围格式化让 status“看起来干净”，这些操作可能破坏其他人的工作。

### 0.3 建立 baseline

修改前先运行最相关的现有小测试：

```sh
cargo test -p tack-tools --lib no_truncation_needed
cargo test -p tack-ai --test retry_tests retry_delay_is_capped
```

Baseline 能告诉你之后的失败是否与修改有关。第一次 Cargo 调用可能需要下载/编译依赖；测试运行本身不得联系真实服务。

---

## 1. 项目 A——为 `format_size` 添加边界测试

### 1.1 写出任务契约

阅读 `crates/tack-tools/src/truncate.rs` 中的 `format_size`。被测行为是：

| 输入 | 预期输出 | 被保护的边界 |
|---|---|---|
| `0` | `"0B"` | 最小字节数 |
| `1023` | `"1023B"` | 低于 KiB 转换点的最后值 |
| `1024` | `"1.0KB"` | 第一个 KiB 值 |
| `1536` | `"1.5KB"` | 一位小数格式 |
| `1024 * 1024` | `"1.0MB"` | MiB 转换点 |

本项目刻意保持函数当前的单位和格式，不重新设计它。用一句话描述任务：

> 用聚焦的表驱动测试保护 `format_size` 的 byte/KB/MB 转换值和一位小数输出。

这是一个逻辑变更，不修改生产行为。

### 1.2 找到测试接缝

`truncate.rs` 已经有带 `use super::*;` 的 `#[cfg(test)] mod tests`。把测试添加到该模块内、其他纯工具测试附近：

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

这样设计的原因：

- 测试与被测工具函数位于同一文件；
- 一张表记录全部转换值；
- 自定义消息能标识失败输入；
- 不需要文件系统、async runtime 或网络；
- 不添加生产 lint allowance。现有测试模块已经有仓库的 test-only `unwrap_used` 允许，而本测试也没有 unwrap。

### 1.3 运行聚焦测试

```sh
cargo test -p tack-tools --lib format_size_boundaries
```

Cargo 测试过滤条件通常是子串。若要精确运行一个单元测试，应在 `--lib` 后使用完整模块路径：

```sh
cargo test -p tack-tools --lib truncate::tests::format_size_boundaries -- --exact
```

短名称与 `--exact` 一起使用可能出现 `running 0 tests`。这是过滤条件错误，不是测试通过；参见[调试手册](debugging-guide.zh-CN.md)。

### 1.4 安全地阅读红色输出

生产代码正确时，新增 test-only 测试应通过。为了练习阅读失败，临时把 `1536` 的预期从 `"1.5KB"` 改成 `"1.4KB"`，重新运行并观察：

- 测试路径；
- 断言 left 和 right；
- `bytes=1536` 上下文；
- 文件和行号。

立即恢复正确预期并重跑到绿色。这只是学习断言输出，不表示生产代码曾经有 bug。

不要提交故意写错的预期值。

### 1.5 扩大验证范围

聚焦测试通过后：

```sh
cargo test -p tack-tools --lib
cargo fmt --all
cargo fmt --all -- --check
cargo clippy -p tack-tools --all-targets -- -D warnings
git diff --check
git diff
```

确认只有预期的测试新增。如果格式化触碰了无关文件，先查原因，不要盲目暂存。

### 1.6 暂存、提交并描述 PR

显式暂存目标文件，不要暂存整个工作区：

```sh
git status
git add crates/tack-tools/src/truncate.rs
git commit -m "test(tools): cover format_size boundaries"
```

合适的 PR 描述：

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

### 1.7 模拟 review

**Reviewer：**“这是否与现有截断测试重复？”

好的回应不是“测试通过了”，而是解释不同契约：

> 现有测试主要覆盖截断预算和输出内容。本用例覆盖 1023/1024、KB/MB 的格式转换及小数格式。如果希望模块更紧凑，我也可以把它合并进现有 formatting 测试。

这个回应既给出证据，也接受不扩大范围的结构建议。

---

## 2. 项目 B——历史尾随换行 bug 实验

### 2.1 先读当前回归测试

在 `truncate.rs` 中找到 `trailing_newline_at_byte_budget_is_not_truncated`。注释记录了旧行为：当所有行都符合预算、只有尾随换行让内容超出一个字节时，结果被错误标记为截断。

不变量是：

> 仅仅终止一条已完整保留行的尾随换行，不是独立内容行，也不能造成错误的截断结果。

测试分两部分：

1. 恰好 100 字节内容加 `\n`，`max_bytes = 100` 时，head 和 tail 都不得截断；
2. 真正超预算的内容仍必须按字节截断。

第二部分防止为了修 bug 而过度纠正、直接禁用截断。

运行当前绿色测试：

```sh
cargo test -p tack-tools --lib trailing_newline_at_byte_budget_is_not_truncated
```

### 2.2 找到保护性代码

在 `truncate_head` 中找到：

```rust
if output.len() == lines.len() {
    // Every line was kept: the over-budget byte was the trailing
    // newline (a line terminator, not content). Not a truncation.
    return untruncated(content, max_lines, max_bytes);
}
```

`truncate_tail` 在没有产生部分行时也有对应保护。重要推理不只是“这个分支能修测试”：

- 循环保留了所有逻辑行；
- 只有尾随终止符能解释为什么超出字节预算；
- 返回原输入会保留尾随换行；
- `untruncated` 产生一致 metadata；
- 真正缺行时仍走正常截断路径。

### 2.3 受控红色实验

**安全条件：**先完成/提交项目 A，确保 `truncate.rs` 没有想保留的未提交修改，并在实验后手动恢复完全相同的代码块。绝不能用大范围 restore 清理。

临时只移除上面展示的 `truncate_head` 保护块，保留周围的 `if output.len() >= max_lines ...` 和 `let content_out`。本实验不要移除 tail 保护块。

再次运行同一个测试。它应在 `head` 断言上失败，值类似：

```text
truncated: true
truncated_by: Some(Lines)
total_lines: 1
total_bytes: 101
output_bytes: 100
```

关键观察是：输出保留了全部 100 个内容字节，metadata 却声称发生截断，并把原因归为行数限制。这个测试能捕获单纯断言内容长度所遗漏的语义错误。

现在恢复完全相同的保护块并重跑：

```sh
cargo test -p tack-tools --lib trailing_newline_at_byte_budget_is_not_truncated
```

最后执行：

```sh
cargo test -p tack-tools --lib
git diff -- crates/tack-tools/src/truncate.rs
```

Diff 中不应保留受控删除。再次强调：**不要提交这个历史修复**，因为它已经存在。本实验的目的是练习隔离根因，并用回归测试证明保护分支的价值。

### 2.4 面对新 bug 时应该怎样做

对当前可复现的真实 bug，顺序与受控实验相反：

1. 添加表达不变量的新回归测试；
2. 在未修复实现上运行，确认因预期原因失败；
3. 做最小生产修改；
4. 运行聚焦测试、package 测试和相关属性测试；
5. 检查相邻负例；
6. 如果原因不直观，在注释中说明分支为什么存在。

真实 bug-fix PR 应包含症状、根因、回归覆盖和兼容性影响。仅写“修复截断”不足以让 reviewer 评估风险。

---

## 3. 项目 C——通过公共 API 测试 retry delay 政策

### 3.1 选择正确 target

`retry_delay_ms` 在 `crates/tack-ai/tests/retry_tests.rs` 中测试，这是一个集成测试 target。集成测试导入 crate 的公共 API，而不是位于源码模块内。

政策契约是：

- attempt 从 1 开始；
- delay 从 `base_delay_ms` 指数增长；
- 结果受 `max_agent_delay_ms` 限制；
- 算术饱和，不溢出。

现有 `retry_delay_is_capped` 已检查默认和自定义上限。本练习增加一个小型 ramp，使第三次 attempt 到达自定义上限，转换过程更易读。

### 3.2 添加测试时，不要把文档注释与 item 分开

把测试放在 `retry_delay_is_capped` 的文档注释**之前**，不要插在注释和函数之间：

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

最后一个用例证明非常大的指数也不会溢出或绕过上限。这里没有真正 sleep：虽然位于 async provider 测试旁，它仍是同步纯政策测试。

运行：

```sh
cargo test -p tack-ai --test retry_tests retry_delay_custom_cap
```

对于顶层函数组成的集成测试，下面的精确形式也有效：

```sh
cargo test -p tack-ai --test retry_tests retry_delay_custom_cap -- --exact
```

与项目 A 的单元测试不同，集成测试完整名称没有 `module::tests::` 前缀。

### 3.3 验证整个 target 和 package

```sh
cargo test -p tack-ai --test retry_tests
cargo test -p tack-ai --lib retry_delay_is_capped
cargo fmt --all -- --check
cargo clippy -p tack-ai --all-targets -- -D warnings
git diff --check
git diff
```

第二条命令可能令人意外：`retry_delay_is_capped` 在集成 target，不在 `--lib`。这里是刻意的**反向练习**。运行它，观察没有匹配到单元测试，然后使用正确 target：

```sh
cargo test -p tack-ai --test retry_tests retry_delay_is_capped
```

始终检查实际执行的测试数量，不要把 `0 passed; 0 failed` 写进验证结果。

### 3.4 练习回应重复覆盖反馈

**Reviewer：**“现有 `retry_delay_is_capped` 已覆盖自定义上限，能否把这些用例并入那个测试？”

这是合理反馈。聚焦的后续修改应当：

1. 把 250/500/600 断言移入现有测试；
2. 删除新的独立测试；
3. 重跑 `cargo test -p tack-ai --test retry_tests retry_delay_is_capped`；
4. 保持修改只在 `retry_tests.rs`。

无论采用哪种组织方式，合适的提交都是：

```sh
git add crates/tack-ai/tests/retry_tests.rs
git commit -m "test(ai): cover custom retry delay cap"
```

这里的经验是：review 修改可以改善结构而不改变补丁意图。不要在同一 PR 中顺便加入无关 retry 分类修改。

---

## 4. 可复用的 PR 工作流程

未来任务可以使用下面的顺序。

### 4.1 定义任务

编辑前先写五行：

```text
观察到的行为：
预期契约：
最小失败用例：
可能的源码和测试接缝：
不在范围内：
```

功能任务把“最小失败用例”换成“最小有用行为”；性能任务增加 baseline 和负载；存储/协议任务增加旧数据和对端兼容要求。

### 4.2 证明 baseline 和回归

- 修改前现有测试应通过，否则精确记录预存失败。
- 新 bug 回归测试应在未修复实现上因预期原因失败。
- 新功能测试应因行为缺失而失败，不是 fixture 本身不能编译。
- 对已经正确的代码，test-only 新增可以立即通过；应确认它覆盖有意义的边界并避免重复。

### 4.3 保持补丁聚焦

- 优先复用最近的现有 helper 和测试模块。
- 不格式化无关模块。
- 不把行为修改与大范围重命名混合。
- 不要为了简化本地练习而新增设置、CLI flag 或协议字段。
- 为微妙不变量写注释，不要逐句复述代码。

### 4.4 按风险匹配检查

| 修改 | 聚焦证据 | 更广证据 |
|---|---|---|
| 纯单元测试 | 命名单元测试 | Package library 测试、fmt、package clippy |
| 集成测试 | `--test` target 中的命名测试 | 整个 target/package 测试 |
| Agent/工具行为 | 场景回归 | 受影响 package 和集成套件 |
| Provider 解析 | 困难 chunk 的 replay | Provider 测试、retry/cancel 场景 |
| Session/协议 | 新旧 fixture 和失败用例 | 迁移/兼容测试、完整 workspace |
| `cfg` 代码 | 平台专项测试 | 目标 OS 和 CI |
| 热路径 | 正确性和 baseline | 对应 Criterion 前后对照 |
| `evals/` | 相关 verifier | `evals/selftest.sh` |
| 文档 flag/settings/hooks | 相关文档 | `evals/docs-audit/static_check.sh` |

正式 PR 前按 `CONTRIBUTING.md` 运行完整 CI 等价检查。教程练习不需要运行所有与修改无关的昂贵 benchmark。

### 4.5 有意识地检查和暂存

```sh
git status
git diff --check
git diff
# 只暂存目标路径。
git add crates/tack-tools/src/truncate.rs
# 提交前检查已暂存文件。
git status
```

如果仓库中有其他人的未提交工作，让它们保持未暂存。这种情况下不要用 `git add .` 图省事。

### 4.6 使用完整 PR 描述

```markdown
## Summary
<一两句话：精确说明行为或覆盖变化。>

## Root cause / motivation
<为什么需要修改；适用时链接 issue。>

## Contract and compatibility
<保持或改变了什么不变量。无外部影响时明确写无。>

## Tests
<实际执行了测试的命令，不要写零测试过滤命令。>
<相关时给出平台、迁移、fuzz 或 benchmark 证据。>

## Out of scope / risks
<刻意未改什么，以及剩余不确定性。>
```

用户可见行为修改应添加所需的 `CHANGELOG.md` 条目；文档保持英文和 zh-CN 同步；Conventional Commit 必须符合实际修改。

---

## 5. Review 和 CI 也是工作的一部分

### 5.1 回应 review

有效的回应循环是：

1. 复现或澄清 review 关注点；
2. 用契约和证据回应；
3. 做最小的后续修改；
4. 重跑相关检查；
5. 解释改了什么。

避免两个极端：只用“测试通过”争论，或不理解就接受所有建议。如果建议会改变兼容性或范围，应主动澄清。

### 5.2 CI 失败时

- 尽可能用相同 package/target 和命令复现。
- 阅读第一个真实失败，不只看最后摘要。
- 区分代码失败、文档漂移、格式、依赖政策和平台行为。
- 文档涉及 CLI/settings/hooks 时运行 `evals/docs-audit/static_check.sh`。
- 修改 `evals/` 下任何内容后运行 `evals/selftest.sh`。
- Ubuntu CI 静默卡死时先保留日志，并阅读 [ci-ubuntu-wedge.zh-CN.md](ci-ubuntu-wedge.zh-CN.md)；不要盲目取消重试。
- 使用[《调试与故障定位手册》](debugging-guide.zh-CN.md)按症状排查。

### 5.3 最终自审

宣布 PR ready 前回答：

- 列出的每条测试命令是否真的运行了一个或多个测试？
- 新回归是否在修复前失败？
- 补丁是否只有一个逻辑变更？
- 无关工作区文件是否保持未暂存？
- 是否考虑错误、取消和兼容性影响？
- 文档和 CHANGELOG 是否按要求更新？
- 能否解释每一行修改为什么存在？

如果都能，就完成了工程闭环，而不只是写出能编译的 Rust。

---

## 6. 后续任务

完成这些项目后，按层级各选一个任务：

1. **覆盖：**为纯 parser 或工具函数添加非重复边界用例。
2. **组合：**完成[进阶教程](rust-intermediate-guide.zh-CN.md)中的 `RecordingProvider` 综合练习。
3. **Bug 修复：**在最窄接缝复现当前 issue，添加失败回归并做聚焦修复。
4. **功能：**实现前先设计最小有用行为、测试、文档和兼容性声明。
5. **Review：**用契约、失败路径和证据检查表审查自己或一个小型现有 PR。

不要从 session 格式重设计、sandbox 修改或完整 agent-loop 重写开始。这些任务需要更多上下文和 review 经验，不只是更多 Rust 语法。

## 附录：工作坊命令地图

```sh
# Baseline
cargo test -p tack-tools --lib no_truncation_needed
cargo test -p tack-ai --test retry_tests retry_delay_is_capped

# 项目 A
cargo test -p tack-tools --lib format_size_boundaries
cargo test -p tack-tools --lib truncate::tests::format_size_boundaries -- --exact
cargo test -p tack-tools --lib

# 项目 B（已修复；只读和受控实验）
cargo test -p tack-tools --lib trailing_newline_at_byte_budget_is_not_truncated

# 项目 C
cargo test -p tack-ai --test retry_tests retry_delay_custom_cap
cargo test -p tack-ai --test retry_tests retry_delay_is_capped
cargo test -p tack-ai --test retry_tests

# 质量与审查
cargo fmt --all -- --check
cargo clippy -p tack-tools --all-targets -- -D warnings
cargo clippy -p tack-ai --all-targets -- -D warnings
git diff --check
git diff
git status
```

当结果与任务契约预测不一致时，继续阅读[《Tack 调试与故障定位手册》](debugging-guide.zh-CN.md)。
