# Tack 调试与故障定位手册：从症状到已验证根因

**[English](debugging-guide.md) | 简体中文**

本手册帮助 Tack 新开发者有方法地调试。它按症状而不是 Rust 章节组织：从符合观察现象的章节开始，建立最小复现，最后取得确定性证据。

请与[《首个 PR 实战工作坊》](first-pr-workshop.zh-CN.md)、[架构文档](architecture.zh-CN.md)和[贡献指南](../CONTRIBUTING.md)一起使用。Session 或协议故障以[兼容性政策](compatibility.zh-CN.md)和[会话 v4 规范](session-v4-protocol.zh-CN.md)为准。

## 0. 调试循环

不要一上来就改代码，直到故障“看起来消失”。使用下面的循环：

1. **保护现场：**保存未提交工作和相关日志，凭据脱敏。
2. **复现：**运行能展示问题的最小命令/测试。
3. **隔离：**缩小 package、target、输入、平台和外部因素。
4. **观察：**阅读第一个真实错误，检查值和事件顺序。
5. **假设：**陈述一个能解释观察结果的机制。
6. **验证假设：**预测如果机制正确，哪个观察会改变。
7. **聚焦修复：**先加回归测试，再做最小纠正。
8. **验证：**重跑聚焦和更广检查，记录实际运行的内容。

非平凡修复前先写一句话：

> 当 ___ 发生时，即使 ___，系统也应该 ___，但目前却 ___。

如果无法填空，通常需要更多观察，而不是更大的补丁。

### 安全规则

- 绝不能让实验迁移代码指向用户会话的唯一副本。
- 绝不能为了让测试通过而把确定性 mock 换成真实 provider。
- 不要把 API Key、OAuth token、私密 header 或 session 内容贴进日志、issue 或 PR。
- 不要对包含所需工作的文件使用 `git restore`/`reset --hard`。
- 静默卡死的 CI job 在考虑日志保留行为前不要盲目取消，见第 11.4 节。

---

## 1. 编译器和 Cargo 故障

### 1.1 缩小反馈范围

先检查受影响 package，而不是每次构建全部：

```sh
cargo check -p tack-tools
cargo check -p tack-agent-core
```

编辑器用于导航，Cargo 输出才是事实来源。大型构建出现很多消息时，先修**第一个主要错误**；后续诊断可能只是连锁反应。

### 1.2 阅读完整诊断

重点看：

- 错误代码和短消息；
- expected 与 found 类型；
- 值在哪里移动或借用；
- 哪个 trait bound 未满足；
- import 和启用的 feature；
- 与 await、捕获或生成 future 相关的 note。

| 诊断 | 首先问 | 更好的应对 |
|---|---|---|
| E0382 已移动值 | 谁消费了它，调用方是否仍需要？ | 借用、重构所有权或有意识 clone |
| E0502/E0506 借用冲突 | 哪些共享/可变借用重叠？ | 缩短作用域或重设计访问 |
| E0106/E0597 生命周期 | 哪个输入拥有返回/引用的数据？ | 返回所有权或绑定到有效输入 |
| E0277 trait bound | 缺少 `Clone`、`Debug`、`Send` 等哪个 trait？ | 合适时 derive/实现，或修改约束 |
| E0308 类型不匹配 | 准确的 expected/found 类型是什么？ | 在边界转换或修改 API |
| E0599 找不到方法 | receiver/type/import/feature 是否正确？ | 导入 trait 或修正类型，不要乱加方法 |
| Future 非 `Send` | 哪个非 `Send` 值活着跨过了 `.await`？ | await 前 drop guard/引用，或重设计所有权 |

Clippy/rustc 建议是假设，不是命令。采用前要理解它为什么保持语义。不要用 blanket `.clone()`、`'static`、`Arc`、`unsafe` 或 lint allow 回应所有权错误。

### 1.3 方法存在，编译器却找不到

检查：

1. receiver 类型（`String` 与 `&str`、引用与值）；
2. 模块可见性（`pub`、`pub(crate)`、private）；
3. 提供方法的 trait 是否在作用域；
4. item 是否位于 Cargo feature 或 `cfg` 后；
5. 是否选择了你以为的 package/版本。

使用精确导航：

```sh
rg -n "trait AgentTool|fn execute\(" crates/tack-agent-core crates/tack-tools
rg -n "pub use .*Provider|pub mod provider" crates/tack-ai/src/lib.rs
```

### 1.4 依赖、lockfile 与离线混淆

区分：

- **依赖下载/解析：**首次安装可能需要网络；
- **测试行为：**测试不得联系真实 provider/服务；
- **`--locked`：**CI 要求已提交 lockfile 足以固定依赖；
- **`--offline`：**只有所需工具链/index/crate 已在本地时才可用。

遇到编译错误，不要首先删除 `Cargo.lock`、全面升级或 `cargo clean`。如果有意修改了依赖或 workspace 版本，应重新生成 lockfile 并审查依赖 diff。

---

## 2. 测试选择与测试输出

### 2.1 `running 0 tests` 不是验证

进程成功退出但没有匹配测试，无法证明目标行为。列出测试名并检查过滤条件：

```sh
cargo test -p tack-tools --lib -- --list
cargo test -p tack-agent-core --test loop_tests -- --list
```

过滤条件通常是子串：

```sh
cargo test -p tack-tools --lib no_truncation_needed
```

`--exact` 要求完整测试名。位于 `truncate::tests` 中的单元测试需要模块路径：

```sh
cargo test -p tack-tools --lib truncate::tests::no_truncation_needed -- --exact
```

`loop_tests.rs` 中的顶层集成测试没有源码模块前缀：

```sh
cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use -- --exact
```

如果看到零测试，检查：

- package（`-p`）；
- library 与命名集成 target（`--lib` 与 `--test`）；
- 子串与精确匹配；
- 完整模块路径；
- feature-gated 或平台-gated 测试。

绝不能把零测试命令写进 PR 验证清单。

### 2.2 让测试输出可见

```sh
cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
RUST_BACKTRACE=1 cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
```

临时用 `dbg!` 检查值，并给断言添加上下文：

```rust
assert_eq!(count_lines(input), expected, "input={input:?}");
```

在 PowerShell 中，应使用 PowerShell 的环境变量语法设置 `RUST_BACKTRACE`，不要直接复制 POSIX 前缀形式。

按以下顺序读断言输出：

1. 测试名和位置；
2. expected/left 与 actual/right；
3. 自定义输入上下文；
4. 第一个 panic，而不是之后的清理失败；
5. fixture 本身是否合法。

### 2.3 本地失败但 CI 通过，或反过来

比较：

- OS 和架构；
- 工作目录和环境变量；
- Cargo feature 和选择的 target；
- 测试并行度和共享全局状态；
- 可用外部 CLI 和 shell；
- 文件系统大小写敏感性和路径分隔符；
- temp 目录与清理；
- 时序和超时余量。

不要仅为消除平台差异而 ignore 测试。要么修正产品/测试契约，要么为真正平台特定场景添加明确的 gate 和说明。

---

## 3. Async 测试或 agent 运行挂起

挂起通常意味着缺少完成条件，不是盲目增加超时的理由。

### 3.1 添加诊断超时

对可能挂起的 stream，采用 retry 测试中的模式：

```rust
let message = tokio::time::timeout(
    std::time::Duration::from_secs(5),
    stream.result(),
)
.await
.expect("stream must produce a final result within five seconds");
```

如果增量事件也重要，先用有界循环/测试 harness 消费，再等待 `result()`。超时把无限挂起变成明确失败，但不会修复底层契约。

### 3.2 检查 producer/consumer 清单

**Producer：**

- 每条成功路径是否都调用 `finish`/`end`？
- 每条错误/取消路径是否发出终止事件和最终结果？
- `?`、`return`、`break` 或 panic 是否能绕过终止？
- 某个 clone 是否意外让 sender 一直存活？
- Provider mock 是否有足够状态来结束编排好的交互？

**Consumer：**

- 所有 sender 关闭后是否仍在等待 `next()`？
- Producer task 卡住时是否在等待 `result()`？
- 是否在终止事件后停止，却漏掉必须 drain 的消息？
- 是否因为没有 receiver 而导致有界 channel 已满？

**`select!` 循环：**

- Channel 关闭后是否禁用分支？否则可能反复选择 `None` 并忙循环。
- 可选分支是否正确使用 `pending()`，而不是立即完成？
- 落选 future 是否适合 drop？
- 是否有明确完成/超时条件？

### 3.3 不要使用无限重复的 mock

工具调用后 agent loop 会请求下一条 provider 响应。如果 provider 永远返回同一个工具调用，loop 可能永远运行。使用 `ScriptedProvider` 这样的有状态队列，并让脚本耗尽时产生清楚的终止错误。

相关现有场景：

```sh
cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use
cargo test -p tack-ai --test retry_tests retrying_provider_synthesizes_terminal_event_for_silent_producer
```

### 3.4 子进程可能让 pipe 一直存活

直接子进程可能已经退出，后代却仍持有继承的 stdout/stderr，因此 pipe reader 永远看不到 EOF。反过来，只杀直接测试/进程也可能留下持有 pipe 的孤儿。

Tack 的 bash executor 用进程树清理和有界输出 drain 处理这个问题。不要通过无限等待所有 reader 来“修复”挂起，应同时检查进程所有权、pipe 关闭和 drain deadline。

---

## 4. 事件缺失、重复、过期或乱序

### 4.1 在正确层建立预期顺序

区分：

1. provider `AssistantMessageEvent`；
2. agent `AgentEvent`；
3. 前端渲染/RPC/ACP 投影；
4. 持久化 `AgentMessage`/session entry。

Adapter 正确时 agent 合并仍可能错误；agent 正确时前端也可能错误消费 delta。使用定向搜索：

```sh
rg -n "AssistantMessageEvent::(TextDelta|Done|Error)" crates/tack-ai crates/tack-agent-core
rg -n "AgentEvent::(MessageUpdate|MessageEnd|AgentEnd)" crates
```

没有证据时，不要同时修改四层。

### 4.2 记录事实，不只有截图

有用观察包括：

- 按到达顺序排列的事件标签；
- content/block/tool-call id；
- 每个事件是否终止；
- 拼接后的 delta 文本；
- 最终累积消息文本；
- tool start/update/end 是否匹配；
- 事件 channel 关闭后的最终结果消息。

`loop_tests.rs` 有 `collect_events`、`tags` 等 helper。对于 coalescing，要同时断言**update 变少**和**拼接文本/最终状态完整**。否则直接丢弃事件也会看起来像优化。

运行：

```sh
cargo test -p tack-agent-core --test loop_tests rapid_stream_deltas_are_coalesced
cargo test -p tack-agent-core --test loop_tests pending_delta_flushes_when_provider_stalls
cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use
```

### 4.3 常见机制

| 症状 | 应检查机制 |
|---|---|
| Provider 停滞时文本不可见 | 缺少 timer/boundary flush |
| UI 持续渲染过期帧 | 可替换部分 update 堆积 |
| 合并后文本消失 | Delta 拼接或 newest-partial 逻辑错误 |
| `MessageEnd` 后仍收到 delta | Overflow/drain 顺序错误 |
| 工具输出尾部缺失 | 进程退出但排队输出未 drain |
| `result()` panic | Producer 未提供要求的最终结果 |

修复其中一种时，应添加复现精确顺序的场景，而不只是测试聚合数量。

---

## 5. Retry 和取消行为错误

### 5.1 保持取消作用域分离

| 作用域 | 预期结果 |
|---|---|
| 用户/运行取消（`options.cancel`） | 以 `StopReason::Aborted` 结束运行 |
| 仅 retry 取消（`retry_cancel`） | 停止 backoff 并返回最后 provider 错误，不是用户 abort |
| 超时 | 应用具体工具/provider 超时政策，不能自动改名用户取消 |

合并这些 token 的重构可能编译通过，却破坏三种行为。取消是协作式的：streaming、sleep、工具和进程边界必须观察 token。

### 5.2 检查每次 backoff 的出口

对每次 retry attempt 枚举：

- 成功；
- 不可重试终止错误；
- 可重试错误且预算剩余；
- retry 预算耗尽；
- stream 中用户取消；
- sleep 中用户取消；
- sleep 中仅 retry 取消；
- 内部 stream 无终止事件 drop。

最终外层 stream 必须恰好一次以正确消息终止。使用短/mock delay 和 timeout，绝不能在单元测试中等真实分钟级 backoff。

```sh
cargo test -p tack-ai --test retry_tests retry_cancel_ends_backoff_with_last_error
cargo test -p tack-ai --test retry_tests retry_cancel_ends_dropped_stream_backoff
cargo test -p tack-ai --test retry_tests retrying_provider_recovers
```

### 5.3 分类 bug 需要相邻用例

如果 `503` 可重试，还要测试：

- 包含 `503` 的 request id；
- `503 quota exceeded`；
- 包含 connection 文本的临时 transport 错误；
- 包含相同 connection 文本的 quota 错误；
- 不应重试的取消文本。

不要让一个生产错误通过的同时，用过宽 substring 使十个相似错误回归。适用时同时运行源码和集成 target 中的分类测试。

---

## 6. Provider 适配器与流式故障

### 6.1 找到失败层

按这个顺序：

1. **请求构造：**模型字段、认证、header、工具 schema、body。
2. **Transport：**HTTP 状态、连接、超时、TLS/proxy（秘密脱敏）。
3. **Wire parser：**SSE/WS 事件边界和厂商 payload 变体。
4. **统一 accumulator：**部分/最终 `AssistantMessage` 和工具调用。
5. **Retry 装饰器：**分类、backoff、终止合成。
6. **Agent/前端：**事件顺序和渲染。

TUI 中看到 provider 错误，不代表问题一定在 TUI。

### 6.2 用 replay 复现，而不是真实账号

先运行现有 replay 测试：

```sh
cargo test -p tack-ai --test sse_replay
cargo test -p tack-ai --test sse_replay_v2
```

添加 fixture 时：

- 凭据和私密内容脱敏；
- 包含真实 chunk 边界，包括 JSON/工具参数和多字节文本内部的边界；
- 按需要断言最终文本/工具调用/stop reason/usage；
- 测试请求构造时检查 request body；
- 契约覆盖时加入畸形或不完整终止行为。

一次性发送完整响应的 fixture 可能错过真正 bug。真实 provider 响应只有在已有确定性本地复现后才适合辅助诊断，且绝不能成为 CI 依赖。

### 6.3 依赖环境的 provider 行为

检查选中的 model/api kind、凭据来源、base URL、feature/provider 注册和本机安装的 CLI。不要把个人环境值写入 fixture。确需依赖外部 executable 的测试，应按明确项目政策隔离/跳过，而不是为了每台开发机改变行为。

---

## 7. Session 解析和迁移故障

### 7.1 先保护用户数据

在复制出的 fixture 上工作。不要用实验迁移代码打开唯一副本，也不要为了让场景“干净”而删除 `.bak`。加密密钥和 session 内容不得进入 bug report。

只检查一次性副本的第一行来识别大格式：

- v4 header：`kind = "header"`、`v = 4` 和 storage layout 字段；
- legacy v3 header：`type = "session"`、`version = 3`；
- 更老的 v1/v2 形状走现有 legacy 迁移链。

阅读 `tack-session/src/v4/codec.rs` 中的 `parse_session_header`，不要根据文件名猜测。

### 7.2 按症状匹配契约

| 症状 | 检查内容 |
|---|---|
| Header 不识别 | 精确 tag/version 字段和 JSON 合法性 |
| Transaction 被拒绝 | `kind`、typed write payload、`seq >= 1` |
| 最后一行消失 | 是否为换行终止的完整行，或允许的 torn tail |
| v3 backend 拒绝 v4 | 选中的 `sessionBackend`；这是防损坏保护 |
| 加密 entry 无法打开 | 正确密钥和加密状态保留；绝不能静默丢弃 |
| 迁移占用大量内存 | 是否仍保留两遍流式处理和有界 tail cache |
| 迁移丢失原数据 | Temp-file/rename 失败路径和保留的 `.bak` |
| 未知记录被改变 | 政策是否要求 typed 保留/custom 保留/原始 backup |

有用的聚焦测试：

```sh
cargo test -p tack-session --lib detects_v4_and_legacy_v3_headers
cargo test -p tack-session --lib rejects_seq_zero_and_malformed_writes
cargo test -p tack-session --test jsonl_proptests
```

### 7.3 分开调试 reader 和 writer

Round-trip 可能隐藏两个相互抵消的 bug。分别测试：

1. 解析已知 fixture 并检查 typed value；
2. 序列化已知 typed value 并比较 JSON 形状；
3. replay transaction log 并检查当前状态；
4. 迁移旧输入并比较得到的 context，而不只是文件是否存在；
5. 发布前注入失败，验证原文件仍可恢复。

任何格式修改都要阅读兼容政策并添加新旧 fixture。不能认为 Rust `Serialize` derive 成功就证明 wire 兼容。

---

## 8. 文件系统、工具和 shell 故障

### 8.1 建立工作环境

记录：

- 进程当前工作目录；
- 解析后的绝对路径（公开时隐藏私密部分）；
- 平台路径分隔符和文件系统大小写行为；
- JSON/schema 校验后的工具参数；
- 权限/plan mode 和 sandbox 政策；
- 选择的 shell 和 executable 解析；
- 与工具相关的环境变量。

测试使用 `Path`/`PathBuf` 和 `std::env::temp_dir()`。不要假设 Windows 有 `/tmp`，或同一 shell 命令在 Git Bash、PowerShell 和 Unix shell 中行为一致。

### 8.2 输出被截断或不是合法 UTF-8

区分字节、Unicode 标量值和用户可见字素簇。Tack 输出工具执行行/字节预算并保持 UTF-8 边界。检查：

- 是字节还是行数限制触发；
- 第一行是否单独超过预算；
- 应使用 head 还是 tail 语义；
- 尾随换行是否被算作内容；
- 完整输出是否 spill 到文件，而模型可见 snapshot 是刻意截断的。

相关测试：

```sh
cargo test -p tack-tools --lib tail_partial_last_line_utf8_safe
cargo test -p tack-tools --lib trailing_newline_at_byte_budget_is_not_truncated
cargo test -p tack-tools --lib overflow_spills_to_complete_temp_file
```

### 8.3 取消没有停止命令

同时检查协作取消和最后清理：

- 执行 future 是否观察 `CancellationToken`？
- 是否杀掉整个进程树，而不只是直接 shell？
- 平台 job/process-group 设置是否成功？
- Future 被 drop 时，`ChildTreeGuard` 是否在 armed 状态运行？
- 后代是否刻意 detached，因而生命周期语义不同？
- 有界 drain 后输出 reader task 是否 abort？

不要用无限或破坏性命令复现。使用短、可控的 sleep/输出 fixture 和 temp 目录。

---

## 9. 平台特定和 feature 特定故障

### 9.1 本地成功不等于平台覆盖

对 `cfg(unix)`、`cfg(windows)`、`cfg(not(unix))`，检查两套实现及共享签名/契约。常见失败包括：

- import/type 只在一个 target 存在；
- Unix 权限或进程组代码复制进共享代码；
- 漏掉 Windows job object/进程树行为；
- 硬编码 `/tmp`、`/`、`$HOME` 或 shell 语法；
- temp 文件仍打开时 rename/delete；
- 测试假设路径大小写敏感。

尽可能在真实平台运行最窄的相关测试。CI 覆盖 Linux、Windows 和 macOS；PR 中说明实际平台覆盖。

### 9.2 区分 Cargo feature 与运行时设置

```sh
cargo check -p tack-app --no-default-features
cargo check -p tack-app --features mermaid
```

Cargo `ext`/`wasm`/`mermaid` feature 改变编译/依赖。Tack 运行时 `features.*` 设置改变行为和 agent 可见性。只在禁用 feature 时出现的 bug，可能是无条件引用可选依赖或错误 runtime fallback。

测试相关启用/禁用组合并保持文档同步。不要为了隐藏 disabled-feature 编译失败而启用重型 feature。

---

## 10. 内存增长和可疑性能

### 10.1 先找无界机制

- 无界 channel 接收部分消息 clone；
- 慢/停滞 consumer 没有背压；
- 每个 delta 都重复 clone 完整 transcript；
- 一次性读取整个迁移/文件/输出到内存；
- 无上限子进程输出或 spill 文件；
- 每次 poll 都序列化完整输出的 snapshot；
- 二次复杂度的 parent/path 查找或渲染。

`OutputAccumulator` 和有界 agent/bash channel 提供了参考设计。只看队列 item 数不够，还要计算每个 item 的最大 payload。

### 10.2 用有界合成输入复现

使用可控数量的 delta、entry 或输出字节。记录内存/时间趋势，不要仅凭一次慢运行下结论。测试应断言语义预算和完整输出，而不是繁忙 CI 上的精确时间。

热路径修改只运行对应 benchmark 的前后对照：

```sh
cargo bench -p tack-session --bench session_parse
cargo bench -p tack-protocol --bench cbor_framing
cargo bench -p tack-ai --bench streaming_json
cargo bench -p tack-tui --bench render
```

确保 fixture 仍走目标 typed 路径，优化器不会丢弃工作。Benchmark 不是正确性测试，功能套件必须保持绿色。

---

## 11. 文档、eval 和 CI 故障

### 11.1 格式、lint 和 rustdoc

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

适当运行 `cargo fmt --all`，然后检查 diff。不要大范围压制生产 `unwrap_used` 或其他 lint。Rustdoc intra-doc link 必须指向具有正确可见性/路径的真实 item。

### 11.2 文档审计报告外部命令 flag

`evals/docs-audit/static_check.sh` 扫描文档中的长命令行选项，检查它们是否与 Tack CLI 漂移。Cargo、git、test harness 和外部工具选项需要带原因的显式排除；真正的 Tack 文档漂移则必须修复。

```sh
bash evals/docs-audit/static_check.sh
```

不要仅为变绿而把真实缺失的 Tack flag 加进排除列表。反过来，也不要为了迷惑扫描器而改写 Cargo 命令。

### 11.3 修改了 evals

```sh
bash evals/selftest.sh
```

每个 task verifier 必须在未解决 fixture 上失败、应用参考解答后通过。两种状态都通过的 verifier 没有测试任务。测试/eval 必须保持确定和离线。

### 11.4 Ubuntu CI 静默或 runner 消失

完整事件见 [ci-ubuntu-wedge.zh-CN.md](ci-ubuntu-wedge.zh-CN.md)。关键经验：

- 区分单个测试挂起和 runner/VM 死亡；
- 继承的子进程 pipe 可能在 supervisor 死亡后仍阻止日志 EOF；
- slim image 中外部 `kill` 可用性和进程树清理很重要；
- 冷缓存和巨大 debug artifact 会造成资源耗尽，看起来像不断移动的挂点；
- 先保留日志/artifact，盲目取消可能毁掉证据。

不要只根据最后可见测试名猜测。挂起可能发生在子进程、构建资源耗尽或日志 drain，而不是该测试。

---

## 12. 写一份有用的诊断报告

求助或提交 bug PR 前，收集：

```text
Commit/版本：
OS/架构：
工作目录（私密部分脱敏）：
准确命令或最小测试：
预期契约：
实际结果，包括第一个错误：
Cargo 实际运行的测试数：
秘密已移除的相关日志：
最小 fixture/复现：
已经排除的因素：
修复后运行的聚焦测试：
兼容性/平台影响：
```

### 快速决策树

```text
能编译吗？
├─ 不能 → 第 1 节：第一个错误、类型/trait/import/feature。
└─ 能
   ├─ 目标测试运行了吗？
   │  └─ 0 个 → 第 2 节：package/target/filter/完整名称。
   ├─ 挂起吗？
   │  └─ → 第 3 节：timeout、终止结果、sender、channel、进程 pipe。
   ├─ 事件/顺序/取消错误？
   │  └─ → 第 4～5 节：记录顺序并区分取消作用域。
   ├─ Provider/session/平台特定？
   │  └─ → 第 6～9 节：replay/fixture/数据副本/目标 OS/feature 矩阵。
   └─ 只有 CI 失败？
      └─ → 第 11 节：相同命令、日志、资源、文档审计、事件记录。
```

### 核心命令

```sh
# 快速编译反馈
cargo check -p tack-tools

# 发现和选择测试
cargo test -p tack-tools --lib -- --list
cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
cargo test -p tack-tools --lib truncate::tests::no_truncation_needed -- --exact

# 日志/backtrace
RUST_BACKTRACE=1 cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use -- --nocapture
RUST_LOG=tack_agent_core=debug cargo run -p tack-app -- --help

# 聚焦 async/provider/session 场景
cargo test -p tack-agent-core --test loop_tests rapid_stream_deltas_are_coalesced
cargo test -p tack-ai --test retry_tests retrying_provider_synthesizes_terminal_event_for_silent_producer
cargo test -p tack-session --lib rejects_seq_zero_and_malformed_writes

# 质量门禁
cargo fmt --all -- --check
bash evals/docs-audit/static_check.sh
git diff --check
git status
```

目标不是背下所有故障模式，而是让每个故障都变得更小、更可观察、更可复现，直到根因和正确回归测试自然清楚起来。
