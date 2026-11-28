# 用 Tack 进阶 Rust：从读懂代码到完成工程修改

**[English](rust-intermediate-guide.md) | 简体中文**

这是 Tack 项目化 Rust 学习系列的第二篇。请先阅读[《用 Tack 学 Rust：新手项目实战教程》](rust-learning-guide.zh-CN.md)，或确保自己已经能解释 struct/enum、所有权与借用、`Option`/`Result`、迭代器、基础 trait，以及 `async fn ... .await` 的含义。

本篇关注下一步：**在修改一段非平凡 Rust 代码之前，怎样先建立正确的推理**。你会研究 Tack 的真实契约、装饰器、取消、迁移、属性测试和 benchmark，最后完成一个 test-only provider 装饰器练习。所有练习都不需要 LLM API Key 或真实 provider。

相关参考：

- [架构文档](architecture.zh-CN.md)：系统结构和运行时流程。
- [兼容性政策](compatibility.zh-CN.md)：外部稳定性承诺。
- [会话 v4 协议](session-v4-protocol.zh-CN.md)：当前会话格式的规范。
- [贡献指南](../CONTRIBUTING.md)：CI 与 PR 要求。

> 本文刻意使用路径和符号名，不使用容易漂移的行号。标为“简化”的片段省略了无关实现细节，请始终以当前检出的源码为准。

## 0. 这里的“进阶”是什么意思

进阶 Rust 不是背下所有生命周期语法，也不是写巧妙的宏。在这个项目中，它意味着能够回答五个问题：

1. **契约：**函数调用前后必须始终满足什么条件？
2. **所有权：**谁拥有每个值，API 为什么借用、克隆或消费它？
3. **运行时：**在并发、取消、失败和背压下会发生什么？
4. **兼容性：**旧数据和外部对端是否仍能互操作？
5. **证据：**哪个测试、fixture、属性或 benchmark 能证明修改正确？

### 学习地图

| 章节 | 工程能力 | Tack 主要示例 |
|---|---|---|
| 1 | 不只读控制流，还要读契约 | `EventStream`、`AgentHooks`、agent event |
| 2 | 设计兼顾所有权效率的 API | `transform_context`、`Cow`、自定义 `Debug` |
| 3 | 组合 trait 与测试替身 | `Provider`、`RetryingProvider`、`ScriptedProvider` |
| 4 | 建模错误和状态转换 | `SessionError`、`StopReason`、retry 终止路径 |
| 5 | 推理 async 取消与背压 | `tokio::select!`、有界 channel、`ChildTreeGuard` |
| 6 | 安全修改持久化数据 | v4 codec、两遍迁移、原子发布 |
| 7 | 构建健壮测试策略 | 场景、replay、属性和 fuzz 测试 |
| 8 | 限制内存并测量性能 | `OutputAccumulator`、Criterion bench |
| 9 | 处理 feature 和平台相关代码 | Cargo feature、`cfg(unix)`、`cfg(windows)` |
| 10 | 完成一次中型 test-only 修改 | `RecordingProvider` 装饰器 |
| 11 | 把 bug 变成可审查 PR | 复现 → 不变量 → 最小修复 → 证据 |

按章节顺序学习，同时把第一篇教程留在手边作为参考。目标不是尽快读完，而是让每次编译器和测试运行都回答更有价值的问题。

---

## 1. 读实现之前，先读契约与不变量

**契约（contract）**是调用方与被调用方可以依赖的约定。**不变量（invariant）**是在结构生命周期或状态转换中必须始终成立的条件。Rust 类型可以在编译期保证一部分不变量，其余则需要运行时检查和测试。

### 1.1 契约不只有函数签名

看 `tack-ai/src/stream.rs` 中的 `EventStream<T, R>`：

```rust
pub struct EventStream<T, R> {
    rx: EventRx<T>,
    result: oneshot::Receiver<R>,
}
```

签名说明它有增量 `T` 事件和一个最终 `R`。完整契约还包括：

- `next().await` 产生事件，并最终返回 `None`；
- `result(self).await` 消费 stream 并返回最终值；
- 每个 producer 都必须调用 `end`/`finish`；
- provider 错误是携带最终消息的终止 `Error` 事件；
- producer 未提供最终结果就 drop，是 producer bug，不是普通流结束。

一次重构可以保留所有字段类型，却因为提前 return 路径 drop sender 而破坏行为。这就是为什么只读 `struct` 远远不够。

**练习：**查看 `AssistantMessageEventSender::finish`，分别写出成功和失败时要求的调用顺序。然后查看 `tack-ai/tests/retry_tests.rs` 中的 `retrying_provider_synthesizes_terminal_event_for_silent_producer`，理解当内部 producer 违反契约时，外层如何守住契约。

### 1.2 用类型让非法状态更难表示

`tack-agent-core/src/hooks.rs` 中的 `BeforeToolCallOutcome` 建模了一个决策：

```rust
pub enum BeforeToolCallOutcome {
    Allow,
    Block { reason: Option<String>, terminate: bool },
    Rewrite { args: Value },
}
```

这比返回 `(bool, Option<Value>, Option<String>)` 更精确：属于每种决策的数据附着在对应变体上。调用方使用 `match`，新增决策时，穷尽 match 会迫使开发者检查相关调用点。

设计或修改 API 时，问自己：

- 两个布尔标志是否可能组合出无意义状态？
- 某个可选字段是否对每个 enum 变体都有意义？
- 一次性操作是否应该消费 `self`？
- 借用视图是否应该用 slice，而不是拥有所有权的 `Vec`？
- 解析后是否应该产生已验证类型，而不是继续传原始字符串？

不要为每个小函数都过度设计新类型。只有当类型结构能消除真实歧义或保护真实不变量时，才增加它。

### 1.3 找到契约的证据

使用三遍阅读法：

```sh
rg -n "pub struct EventStream|pub fn finish|pub async fn result" crates/tack-ai/src/stream.rs
rg -n "without_terminal|terminal_event|finish\(" crates/tack-ai/tests crates/tack-agent-core/tests
rg -n "AgentEvent::AgentEnd|StopReason::Error" crates/tack-agent-core/src/agent_loop.rs
```

1. **声明：**类型和文档注释。
2. **转换：**构造函数、修改方法、终止/错误路径。
3. **证据：**刻意覆盖边界和非法状态的测试。

做较大修改前，先写一段契约笔记：

```text
可以假设的输入：
必须保持的输出：
事件及其顺序：
错误和取消：
数据是拥有还是借用：
外部兼容性：
证明每一条的测试：
```

这一小段文字经常能在问题变成编译错误或 review 意见之前，暴露缺失的需求。

---

## 2. 设计兼顾所有权效率的 API 边界

新手阶段学会“避免不必要 clone”后，进阶问题变成：所有权应该在哪里跨过边界，常见路径的代价是什么？

### 2.1 Hook 边界上的写时克隆

`AgentHooks::transform_context` 有一个重要契约：

```rust
async fn transform_context(
    &self,
    _messages: &[AgentMessage],
) -> Option<Vec<AgentMessage>> {
    None
}
```

输入是借用。`None` 表示“原样传递 context”，所以默认路径不会深拷贝消息历史。`Some(messages)` 表示 hook 确实重写了 context，并提供拥有所有权的替代值。

这是**用 `Option` 表达的写时克隆 API**，尽管没有使用 `Cow` 类型。它让常见 no-op 路径避免分配，同时不隐藏真正重写时的成本。

修改这种 API 时：

- 不要为了表示“未修改”而返回 `Some(messages.to_vec())`；
- 保留“没有重写”和“替换为空 vector”的区别（`Some(Vec::new())` 是权威删除）；
- 合并 hook 输出前，检查调用方的 fallback 顺序；
- 同时测试 no-op 和权威空值行为。

`loop_tests.rs` 中相关场景包括 `full_system_transform_can_delete_prompt_and_tools_without_fallback_or_session_mutation` 和 `full_system_transform_replayed_prompt_and_empty_tools_are_authoritative`。

### 2.2 在必须拥有之前一直借用

`truncate_tail` 组装行时使用 `std::borrow::Cow<'_, str>`：

```rust
let mut output: Vec<Cow<'_, str>> = Vec::new();

// 完整的输入行不需要新的 String 分配。
output.push(Cow::Borrowed(*line));

// 被截断的行必须拥有所有权。
output.push(Cow::Owned(truncated_line));
```

当大多数值可以借用、少数分支必须拥有修改结果时，`Cow`（clone on write，写时克隆）很合适。它并非自动更好：生命周期和 enum 复杂度必须换来有意义的分配节省。

实用的 API 检查表：

| 需求 | 可能的参数/返回值 |
|---|---|
| 只读文本，调用后不保留 | `&str` |
| 只读序列，调用后不保留 | `&[T]` |
| 调用后仍需存储文本 | `String` |
| 返回由调用方拥有的集合 | `Vec<T>` |
| 通常借用，偶尔修改 | 合适时使用 `Cow<'_, T>` |
| 共享长寿命实现 | `Arc<dyn Trait>` |
| 消费一次性 producer | 按值接收 `self` |

在引入复杂零拷贝抽象前，先分析或测量热路径。清晰度本身也是价值。

### 2.3 在 task 边界有意识地 clone

`RetryingProvider::stream` 在 `tokio::spawn(async move { ... })` 前 clone 了 `model`、`context`、`options`、callback 和 `Arc` 句柄。这些 clone 有明确原因： spawned task 必须在 `stream` 返回后继续拥有数据。

区分：

- 对 `Arc<dyn Provider>` 调用 `inner.clone()`：克隆共享句柄；
- `context.clone()`：克隆独立尝试所需的 context 数据；
- `options.clone()`：让 retry 循环拥有自己的 options 值，而其中 cancellation token 仍表示共享的取消作用域；
- `event.final_message()`：从借用事件中克隆最终消息，因为 retry 逻辑既要转发事件，又要检查/移动结果。

进阶问题不是“怎样删掉所有 clone？”，而是“哪个 clone 表达了真实的所有权需求，哪个只是在掩盖不良的生命周期设计？”

### 2.4 实现 `Debug` 时避免泄密和巨型负载

一些运行时类型手动实现 `std::fmt::Debug`。例如 `AgentLoopConfig` 只打印 model id、执行模式等选定字段，不打印所有 provider、hook、凭据或工具负载。

手动实现适用于：

- trait object 没有有用的自动 `Debug` 输出；
- 凭据或 header 不得泄漏；
- 完整 transcript 会让日志不可用；
- 只有少数字段足以标识运行时状态。

Workspace 对缺少 `Debug` 实现发出警告。这不代表“盲目 derive `Debug`”，而是要求提供有意设计的诊断信息。

### 练习：不改变行为，审查分配

选择 `AssistantMessage::text`、`AgentHooks::transform_context` 和 `RetryingProvider::stream`，分别写下：

1. 借用的输入；
2. 拥有所有权的输出；
3. 常见路径上的 clone；
4. 只在慢路径/后台路径上的 clone；
5. 如果把借用改成拥有所有权的默认值，会破坏哪一种行为。

暂时不要优化。这个练习训练你同时看到成本和语义。

---

## 3. 用 trait 组合行为，而不是重写核心

Tack 在 provider、工具和 hook 边界使用 trait。进阶 Rust 不只要求理解 `impl Trait`，还要理解这些边界如何组合。

### 3.1 默认方法与空对象模式

`AgentHooks` 的每个方法都有默认实现。no-op 实现是：

```rust
#[derive(Clone, Debug, Default)]
pub struct NoopHooks;

#[async_trait]
impl AgentHooks for NoopHooks {}
```

这有时称为**空对象模式（null-object pattern）**：调用方使用一个默认什么都不做的真实 trait object，而不是每次调用前检查 `Option<Arc<dyn AgentHooks>>`。

默认方法适合可选拦截点，但会给装饰器带来风险：如果 `WrapperHooks` 应委托给内部 hook，却忘了 override 某方法，运行的就是默认实现而不是内部行为。包装带很多默认方法的 trait 时，必须明确决定**每个**方法怎样委托。

### 3.2 装饰器模式：`RetryingProvider`

`RetryingProvider` 与内部 provider 实现相同的 `Provider` trait：

```rust
pub struct RetryingProvider {
    pub inner: Arc<dyn Provider>,
    pub policy: RetryPolicy,
    pub on_retry_scheduled: Option<RetryScheduledCallback>,
}
```

概念上：

```text
agent loop
   │
   ▼
RetryingProvider ── 委托每次尝试 ──▶ Arc<dyn Provider>
   │                                   │
   ├─ 转发增量事件                     ├─ 生产环境为真实适配器
   ├─ 分类终止错误                     └─ 测试中为 scripted mock
   ├─ backoff 等待期间响应取消
   └─ 保证一个终止事件/结果
```

因为输入输出契约不变，agent loop 不需要单独的“带重试 agent loop”。这就是通过动态分发实现的装饰器模式。

它也说明为什么**保持契约**比仅仅编译通过更重要：

- 失败尝试的部分事件会被转发；
- 终止成功会被转发并结束外层 stream；
- backoff 中取消返回 `Aborted`；
- 仅取消 retry 返回最后一次 provider `Error`，不是用户 abort；
- 内部 stream 没有终止事件就关闭时，外层 consumer 不能一直挂起。

### 3.3 带显式 future 约束的泛型闭包

`retry_assistant_call` 使用另一种抽象：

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

可以理解为：

- `F` 是可以重复调用的闭包/函数（`FnMut`）；
- 每次调用返回相同 future 类型 `Fut`；
- 轮询这个 future 得到 `AssistantMessage`；
- 这些约束允许 retry future 跨越所需的 async/线程边界。

具体 producer 类型已知、静态分发有价值时使用泛型；需要把异构实现存到同一个长寿命接口后时使用 `Arc<dyn Provider>`。没有哪一种天然“更 Rust”。

### 3.4 在同一个接缝设计测试替身

`ScriptedProvider` 实现 `Provider`，`MockTool` 实现 `AgentTool`。它们不用修改 `agent_loop` 就能替换基础设施。

好的测试替身应当：

- 实现相同契约，包括终止事件；
- 行为确定；
- 只记录断言需要的观察值；
- 系统会重复调用时可以是有状态的；
- 尽量避免真实凭据、远程服务和 wall-clock 依赖。

糟糕的 mock 只让 happy path 编译通过，却违反 stream 终止契约、永远重复一个工具调用，或隐藏恰好被测的并发行为。

---

## 4. 把错误和状态转换当成设计的一部分

现在你已经了解 `Result<T, E>`。下一步是选择正确的错误**边界**，并在跨界时保持状态机语义。

### 4.1 Tack 中不同的错误通道

| 边界 | 表示方式 | 原因 |
|---|---|---|
| 专注 I/O | `std::io::Result<T>` | 调用方需要原始 I/O 类别 |
| 会话领域 | `SessionError` / `V4Error` enum | 结构化类别和 `From` 转换 |
| 应用入口 | `anyhow::Result<T>` 加上下文 | 方便的顶层诊断 |
| Provider stream | `Error` 事件 + 最终 `AssistantMessage` | 错误和数据走同一 async stream |
| 工具执行 | `Result<AgentToolResult, String>` | loop 把失败转换为模型可见结果 |

不要过早把每层都压平成 `String`，也不要因为结构化错误很好就引入庞大的应用全局错误 enum。错误类型应匹配调用方需要作出的决策。

### 4.2 Retry 分类是策略，不只是解析

`is_retryable_assistant_error` 先要求 `StopReason::Error`，再分类消息。成功响应里出现一段类似 transport 的字符串，并不等于可重试的 assistant 失败。

实现会区分：

- HTTP `503` 与包含 `503` 的 request id；
- 临时 overloaded 与 `insufficient_quota`；
- 临时 provider 故障与持久的区域/路由失败；
- 取消与值得重试的错误。

过宽的 substring 很容易让这里回归。`tack-ai/src/retry.rs` 和 `tack-ai/tests/retry_tests.rs` 的测试覆盖相似标识符、数字边界和流中途 transport 失败。

运行聚焦分类测试：

```sh
cargo test -p tack-ai --lib non_retryable_table_covers_limits_and_lookalike_identifiers
cargo test -p tack-ai --test retry_tests classifier_transient_vs_quota
```

### 4.3 每个出口都需要明确的终止状态

对 producer task，枚举所有出口：

```text
正常终止事件
不可重试的终止错误
重试后成功
重试预算耗尽
consumer 被 drop
用户取消
仅 retry 取消
内部 stream 无终止事件关闭
panic 或意外失败（需要明确的隔离决策）
```

`RetryingProvider` 很值得精读，因为它显式处理这些情况，并在内部 stream 违反终止契约时合成最终错误。每增加一个 `return`、`break`、`?` 或 `continue`，都要问它对应表中的哪一行。

### 4.4 回归测试应该陈述策略

`test_error_503` 是较弱的测试名；`non_retryable_error_does_not_fallback` 或 `retry_cancel_ends_backoff_with_last_error` 更清楚地说明规则。

添加用例时，也加入相邻的负例：

```text
“503 temporary overload” 必须重试。
“request id 503xyz” 不能被制造成 HTTP 状态。
“503 quota exceeded” 不能只因包含 503 就重试。
```

这样的组合比单个 happy-path 断言更能记录意图。

---

## 5. Async 工程：取消、背压与清理

当多件事可能同时完成时，async 代码就会变难。Tack 的实现提供了具体的推理示例。

### 5.1 `tokio::select!` 是多个结果之间的竞争

简化后的 backoff 如下：

```rust
tokio::select! {
    _ = options.cancel.cancelled() => {
        // 以 Aborted 结束整个运行。
    }
    _ = async {
        match &options.retry_cancel {
            Some(token) => token.cancelled().await,
            None => std::future::pending().await,
        }
    } => {
        // 只以最后一次 provider Error 结束当前 retry backoff。
    }
    _ = tokio::time::sleep(delay) => {
        // 开始下一次尝试。
    }
}
```

当可选分支必须永不完成时，`pending()` 很有用。两个取消作用域故意产生不同最终状态。把它们合并成一个 token 的重构可能仍能编译，却破坏用户可见语义。

编写 `select!` 时问自己：

- 落选的 future 会怎样？drop 它们是否取消安全？
- 某分支是否会反复立即完成并导致忙循环？
- channel 关闭后是否禁用了对应分支？
- 对可能永不结束的操作是否有显式超时？
- 每个分支发出什么终止事件/结果？

### 5.2 背压是一种资源管理策略

Tack 在若干热边界使用有界 channel：

- agent event：有界队列，并合并可替换的流式 update；
- bash stdout/stderr：有界 chunk channel，让慢 consumer 对 reader 施加背压；
- provider event stream：基础原语使用无界 receiver，在 agent 边界进行更强处理。

有界 channel 并不能解决一切。仍需决定：

- 哪些事件可以合并或丢弃；
- 哪些事件绝不能丢失；
- drain overflow mailbox 时怎样保持顺序；
- consumer 消失时怎么办；
- 队列按字节而不仅是按 item 计算可能多大。

`rapid_stream_deltas_are_coalesced` 同时验证 update 事件变少和拼接文本完整。这很重要：只测“事件变少”会让简单丢弃 delta 的错误实现也通过。

运行这些 async 回归场景：

```sh
cargo test -p tack-agent-core --test loop_tests rapid_stream_deltas_are_coalesced
cargo test -p tack-agent-core --test loop_tests pending_delta_flushes_when_provider_stalls
cargo test -p tack-ai --test retry_tests retry_cancel_ends_backoff_with_last_error
```

### 5.3 Drop future 不等于清理其资源

`LocalBashExecutor` 使用 `ChildTreeGuard`（简化）：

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

Executor 在有意完成时 disarm guard。如果 async future 在此之前被 drop，`Drop` 会执行最后的进程树清理。这就是 RAII：资源清理绑定到所有权和作用域。

不要以为 `tokio::select!`、task abort 或提前 return 会自动执行只存在于正常成功路径上的平台清理。值 drop 时会运行析构器，但外部资源仍可能需要显式 guard，以及对进程组、文件或锁的细致处理。

### 5.4 Channel 关闭和 drain 语义也是行为

Bash executor 有两个不同关注点：

1. 等待进程完成/取消/超时；
2. drain reader task 已排队的输出。

它刻意**不**无限等待 pipe EOF：分离的孙进程可能继承 pipe 并一直持有。有限安静窗口和最大 drain deadline 既保留输出，又避免永远挂起。

这体现了进阶原则：“等待所有 task”并不总是正确的结构化并发实现。正确条件取决于外部进程/pipe 契约。

### 5.5 锁与 `.await`

持有 guard 跨 `.await` 前问自己：

- Future 是否需要 `Send`？
- 其他 task 是否可能在 await 完成前需要同一把锁？
- 临界区是否只应保护一次短状态修改？
- 应该使用 Tokio async mutex，还是在 await 前 drop 同步 guard？

不要机械地把每个 `std::sync::Mutex` 换成 `tokio::sync::Mutex`。短的同步状态更新通常适合标准 mutex；用户 I/O、网络请求和长等待通常不应在任何一种 guard 内执行。

---

## 6. 持久化格式与迁移：正确性优先于方便

与修改用户数据相比，修改内部 Rust struct 的成本很低。Tack 永久支持读取 v1～v4 会话格式，默认写 v4，并保留显式旧版 v3 写入路径。

### 6.1 把存储形状与领域行为分开

v4 codec 区分 header，并解析一行事务：

```rust
pub fn parse_session_header(line: &str) -> Option<ParsedSessionHeader>;
pub fn parse_transaction(line: &str) -> Result<Vec<V4Write>, String>;
pub fn serialize_transaction(writes: &[V4Write]) -> String;
```

注意三种不同契约：

- header 探测返回 `Option`，因为一行可能根本不是可识别 header；
- transaction 解析返回 `Result`，因为存储格式损坏是错误；
- 序列化返回 `String`，依赖“类型化值可序列化”这一内部不变量。

`V4Write` 使用 `#[serde(tag = "kind")]`；嵌套 entry 数据用 `#[serde(flatten)]` 展开结构字段。这些属性是协议设计，不是装饰性的 Rust 标注。

### 6.2 验证必须包括语义规则

`parse_transaction` 不只做 JSON 反序列化，还验证序号至少为 1。语法上合法的 JSON 值仍可能不是合法事务。

修改 parser 时至少测试：

- 合法单 write 对象；
- 合法多 write 数组；
- 如果允许，空事务数组；
- 非法 JSON；
- 错误 tag/kind；
- `seq = 0` 等语义非法值；
- 前向兼容要求忽略时的未知未来字段；
- 存储规范要求丢弃时的 torn final line。

运行现有 codec 测试：

```sh
cargo test -p tack-session --lib detects_v4_and_legacy_v3_headers
cargo test -p tack-session --lib rejects_seq_zero_and_malformed_writes
```

### 6.3 迁移同时是流式处理和崩溃安全问题

`migrate_v3_to_v4` 使用两遍处理：

1. 建立结构索引，不保留所有 payload；
2. 再次流式读取文件，物化保留的 v4 entry，只缓存 compaction tail 需要的消息。

它还会：

- 按迁移政策保留未知/扩展数据；
- 把原文件保留为 `<path>.bak`；
- 在同目录临时文件中暂存输出；
- 通过平台感知 rename 发布；
- 保留加密状态，拒绝无法解密的输入。

一行式 `read_to_string` → transform → `write` 的迁移在 Rust 写法上更简单，工程上却差得多：内存高、失败时可能丢数据，也没有安全恢复能力。

### 6.4 兼容性检查表

修改 session/protocol 代码前：

1. 阅读 [compatibility.zh-CN.md](compatibility.zh-CN.md) 和格式规范。
2. 判断修改属于内部、增量兼容还是 wire-breaking。
3. 按要求保留旧 reader/writer 和 migration。
4. 添加旧版本 fixture、新版本 round-trip 和失败用例。
5. 测试崩溃/失败行为，不只测试成功迁移。
6. 更新受影响文档的两种语言版本。
7. 不要“清理”兼容性要求保留的未知字段或记录。

第一次做存储相关修改时，应给现有 codec 增加测试，而不是引入 v5 或修改序列化属性。

---

## 7. 构建分层测试策略

不同测试回答不同问题。成熟的修改会选择覆盖真实风险的最小证据组合。

### 7.1 场景测试：验证组件交互

`loop_tests.rs` 用 scripted provider 和 mock 工具驱动 agent loop。事件顺序、fallback、取消、hook 顺序和工具并行/串行行为适合场景测试。

例如：

```sh
cargo test -p tack-agent-core --test loop_tests parallel_execution_order_guarantees
cargo test -p tack-agent-core --test loop_tests cancel_mid_tool_batch_aborts_remaining_tool_calls_sequential
cargo test -p tack-agent-core --test loop_tests before_tool_call_block_produces_error_result
```

长测试可以先读断言再读 setup：预期契约会告诉你哪些 fixture 重要。

### 7.2 Replay/fixture 测试：复现外部 transcript

Provider replay 测试把录制的 SSE/wire 输入送进适配器，适合增量解析和厂商事件翻译。Fixture 必须确定且脱敏；绝不能在 CI 中改成真实 API 调用。

好的 replay fixture 应包含困难的 chunk 边界，而不是一次交付完整响应。Parser bug 经常出现在两个 chunk 之间。

### 7.3 属性测试：对生成输入陈述不变量

`tack-session/tests/jsonl_proptests.rs` 同时检查：

- 任意行不会使 parser panic；
- 合法 message entry 能完成序列化 round-trip。

简化属性如下：

```rust
proptest! {
    #[test]
    fn session_line_parse_never_panics(line in ".*") {
        let _ = SessionLine::parse(&line);
    }
}
```

常见有用属性：

- parser 对任意字节/文本不 panic；
- encode → decode 得到原值；
- 在每个边界切分输入与整体解析等价；
- 输出永不超过文档规定的资源预算；
- 优化实现与简单参考实现等价。

不要写只是重复实现同一公式的属性；它无法发现共同的理解错误。

### 练习：为 `count_lines` 添加属性测试

在 `tack-tools/src/truncate.rs` 现有测试模块中添加：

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

它把无分配的优化函数与同文件较简单的分行实现比较。运行：

```sh
cargo test -p tack-tools --lib count_lines_matches_simple_reference
```

如果失败，保存最小化输入，并同时添加一个普通回归测试。属性测试与示例测试应当互补。

### 7.4 Fuzz 测试：持续搜索敌意输入形状

独立的 `fuzz/` workspace 面向 session line、CBOR payload、JSON repair 和 extension envelope 等公共解析入口。`session_line` 检查 parse/re-serialize/re-parse 不 panic。

安装 `cargo-fuzz` 后，示例命令为：

```sh
cargo +nightly fuzz run session_line
```

Fuzzing 不能替代确定性测试。发现 crash 时：

1. 保存 artifact；
2. 复现；
3. 最小化；
4. 添加普通回归或属性测试；
5. 修复 bug；
6. 重跑 fuzz target。

不要对生产凭据或服务运行 fuzzer，也不要随意把 fuzz 依赖加入主 workspace。

### 7.5 让 async 测试保持确定性

- 同步优先使用显式 channel，而不是随意 sleep。
- 测试 timer 时允许调度误差，并断言语义结果。
- 对契约违反时可能挂起的操作加超时。
- 确保每个 mock provider 发出终止事件/结果。
- 避免共享环境/全局状态，或认真串行化并恢复。
- 使用 `tempfile` 和平台 temp 目录，不要硬编码 `/tmp`。

五十次 CI 失败一次的测试不是“基本可靠”；它是需要调查的测试或产品并发 bug。

---

## 8. 先限制资源，再测量性能

性能工作首先关注无界行为和算法复杂度，不是微优化每一行。

### 8.1 找到资源预算

`tack-tools/src/accumulator.rs` 中 `OutputAccumulator` 有多项预算：

- 有界的内存输出头部；
- 溢出到完整临时输出文件；
- spill 文件硬上限，避免写满磁盘；
- 截断后的模型可见 snapshot；
- 跨 snapshot 重用的稳定持久化路径。

`append(&mut self, data: &[u8])` 借用输入 chunk，只按需要在内部 buffer/file 间转移。这里所有权服务于资源政策。

项目中的其他预算包括有界事件队列、UTF-8 安全的输出截断，以及只建立结构索引而非把所有 payload 放进内存的流式迁移。

审查修改时，问以下情况会怎样：

- 无限或数 GB 的输出流；
- 停滞的 consumer；
- 一万条 session entry；
- 大量同时运行的后台任务；
- 超大图片或消息；
- 高频产生微小 delta 的 provider。

### 8.2 先看复杂度，再微调分配

复杂度问题示例：

- 每个新 token 是否重扫或克隆整个 transcript？
- 查找 session entry 时是否每个 parent 都扫描 vector，形成二次复杂度？
- 每次 poll 是否序列化完整输出？
- 只有一行变化时 renderer 是否重画每一行？

`build_session_path` 在沿 parent 行走前先建 `HashMap`，避免反复线性查找。`OutputAccumulator::len` 是 O(1)，所以实时 viewer 不必通过 snapshot 检测增长。

### 8.3 用真实输入运行 Criterion

Tack 有 session parsing、CBOR framing、streaming JSON 和 TUI 相关 bench。只运行与修改相关的 bench：

```sh
cargo bench -p tack-session --bench session_parse
cargo bench -p tack-protocol --bench cbor_framing
cargo bench -p tack-ai --bench streaming_json
cargo bench -p tack-tui --bench render
```

`session_parse` 尤其值得学习：

- 使用真实感 JSONL entry 和长工具输出；
- 检查样本走 typed parser 路径，避免 schema 漂移后悄悄测量廉价 fallback；
- 测量多种输入规模；
- 使用 `black_box` 防止优化器丢弃被测工作。

在同一机器和负载上比较修改前后。不要把一次有噪声的运行当成证明。保持功能测试绿色，在性能 PR 中记录 Criterion 摘要，也不要为了获得 bench 输入引入网络依赖。

### 8.4 安全的优化流程

1. 编写或找到正确性测试和真实 benchmark。
2. 测量未修改的 baseline。
3. 陈述预期的复杂度/分配改进。
4. 做一个聚焦修改。
5. 运行普通和属性测试。
6. 再测量，检查实际执行的是否确实是目标路径。
7. 如果收益只是噪声却让代码更难懂，就撤销优化。

---

## 9. Feature 与平台相关 Rust

### 9.1 `#[cfg]` 改变编译内容

Tack 中的示例包括：

```rust
#[cfg(unix)]
fn set_dir_private(path: &Path) { /* Unix permissions */ }

#[cfg(not(unix))]
fn set_dir_private(_path: &Path) {}
```

它在不同 target 上提供相同函数名和平台合适的实现。其他代码用 `#[cfg(windows)]` 处理 Windows job object、进程和 Git Bash 行为。

安全修改规则：

- 保持跨平台 API 契约一致；
- 不要在未保护代码中引用平台专属 import/type；
- 不只测编译，还要测路径、权限和进程语义；
- 使用 `std::env::temp_dir()` 和 `Path`/`PathBuf`，不要假设 `/tmp` 或 `/` 分隔符；
- 简化前先阅读解释平台行为的现有注释。

CI 在 Linux、Windows 和 macOS 上运行。本机 OS 通过并不覆盖其他实现。

### 9.2 Cargo feature 是另一个维度

`cfg(unix)` 选择目标平台；Cargo feature 选择可选 package 功能。`tack-app` 默认有 `ext`、`wasm` feature，以及可选 `mermaid` 支持。

有用的编译检查：

```sh
cargo check -p tack-app --no-default-features
cargo check -p tack-app --features mermaid
```

第二条会启用更大的渲染依赖栈，可能较慢。Feature 修改需要同时检查启用和禁用组合，并同步 feature 文档。

不要混淆：

- **target 专属依赖/代码**（`cfg(windows)`）；
- **可选 feature 依赖**（由 feature 激活的 `dep:...`）；
- **运行时设置**（Tack 设置中的 `features.*`），虽然单词相同，却不是 Cargo feature。

---

## 10. 综合练习：在测试中编写透明 provider 装饰器

这个练习结合所有权、trait object、异步 stream 和场景测试，而且不改变生产行为。你将在 `crates/tack-agent-core/tests/loop_tests.rs` 中添加 `RecordingProvider`。

### 10.1 需求

装饰器必须：

1. 包装 `Arc<dyn Provider>`；
2. 委托前把借用的 `Context` 克隆成拥有所有权的记录；
3. 原样返回内部 provider stream，保持全部事件顺序、错误、取消和最终结果行为；
4. 让测试能断言简单纯文本响应只调用一次 provider；
5. 不访问网络。

原样返回内部 stream 是刻意设计。手动转发每个事件会引入额外终止/取消失败模式，让练习失焦。

### 10.2 添加装饰器

把下面代码放到 `loop_tests.rs` 中 `ScriptedProvider` 实现之后：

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

继续前先分析：

- `Arc<dyn Provider>` 允许任意具体内部 provider。
- `Arc<Mutex<Vec<Context>>>` 让 provider 被移动进 `AgentLoopConfig` 后，测试仍持有观察句柄。
- 锁在 `push` 语句结束时释放，早于创建内部 stream，没有 guard 跨 await。
- `context.clone()` 是必需的，因为测试要比这次借用调用活得更久。
- `Provider::complete` 仍可通过默认实现工作，而默认实现会调用这个被 override 的 `stream`。

### 10.3 添加场景测试

把下面测试添加到 `multi_turn_tool_use` 附近：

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

运行：

```sh
cargo test -p tack-agent-core --test loop_tests recording_provider_preserves_stream_and_records_context
cargo test -p tack-agent-core --test loop_tests
```

### 10.4 审查自己的实现

在模拟 PR 描述中回答：

1. 为什么 `RecordingProvider` 是装饰器，而不是新的 agent-loop 模式？
2. 为什么 `make_config` 需要 `Arc<dyn Provider>` 时能接受 `Arc<RecordingProvider>`？
3. 如果装饰器试图返回 `inner.complete(...)` 而不是 stream，会发生什么？
4. 原样返回内部 stream 自动保持了哪些 stream 保证？
5. 为什么没有 context 次数断言时，仅断言最终文本不够？

### 可选后续，不适合作为第一个 PR

设计一个统计终止事件次数的事件转发装饰器。动手前先规定 consumer-drop、内部静默关闭和两种取消结果的行为，并与 `RetryingProvider` 比较。没有这些路径的测试，不要在简单练习中增加手动转发。

---

## 11. 把 bug 变成聚焦、可审查的 PR

中型修改可以使用下面的流程。

### 第 1 步：复现并缩小

- 捕获最小的失败输入/事件序列。
- 找出被违反的公共或内部契约。
- 排除本机凭据、机器特定 CLI 和网络因素。
- 找到最近的现有测试模块和 helper。

用一句话写出不变量：

```text
当 ___ 时，即使 ___，实现也必须 ___。
```

例如：“当内部 provider 无终止事件关闭时，即使 retry 预算耗尽，外层 stream 也必须以错误结束，而不是挂起。”

### 第 2 步：添加失败的 characterization/regression 测试

- 放在能复现行为的最窄接缝。
- 断言不变量，而不是偶然实现细节。
- 涉及分类时加入相邻负例。
- 修复生产代码前，确认它因预期原因失败。

Async 代码加超时，让 bug 产生失败而不是挂住 job。

### 第 3 步：做最小生产修改

- 避免无关清理和大范围重命名。
- 除非设计明确要求，保持所有权和外部 API 形状。
- 重新检查 `?`、`return`、`break` 或取消引入的每个提前出口。
- 如果下一位读者可能重复同一个 bug，在注释中解释为什么。

### 第 4 步：按风险扩展证据

```sh
# 迭代时运行聚焦测试。
cargo test -p <package> <test-filter>

# 聚焦测试通过后运行 package 测试。
cargo test -p <package>

# 格式化与 lint。
cargo fmt --all
cargo clippy -p <package> --all-targets -- -D warnings

# 正式 PR 前的 CI 等价检查。
cargo test --locked --workspace
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

存储修改增加 migration/fixture 测试；`cfg` 代码做目标平台验证；热路径附上对应 Criterion 结果。修改 `evals/` 下任何内容后运行 `evals/selftest.sh`。

### 第 5 步：像维护者一样审查 diff

```sh
git diff --check
git diff
git status
```

检查表：

- 是否只有一个逻辑变更？
- 测试在旧实现上是否失败？
- 错误/取消/终止路径是否覆盖？
- 外部格式是否不变，或已刻意迁移并记录？
- 测试是否确定且离线？
- 英文和 zh-CN 文档是否同步？
- 用户可见行为是否需要 CHANGELOG？
- Conventional Commit 的 scope 是否符合实际修改？

有用的 PR 描述包含：症状、根因、不变量、最小修复、已运行测试、兼容性影响和剩余平台/性能风险。

---

## 12. 接下来学什么

### 四个项目的渐进路线

1. **Test-only 属性测试：**添加 `count_lines_matches_simple_reference`，运行完整 `tack-tools` library 测试。
2. **Test-only 装饰器：**完成 `RecordingProvider`，运行全部 `loop_tests`。
3. **小 bug 修复：**选择一个现有 parser/retry/取消边界，先加失败回归测试，再做最小修复。
4. **可测量优化或功能：**完成前面步骤后，再用 benchmark 修改一个热路径，或添加一个边界清楚、带文档和兼容性审查的行为。

### 自测问题

1. 为什么类型正确的 stream 重构仍可能让 consumer 挂起？
2. 为什么 `transform_context` 返回 `Option<Vec<_>>`，而不是总返回 `Vec<_>`？
3. 克隆 `Arc` 与克隆 `Context` 有什么区别？
4. 为什么装饰器必须考虑带默认实现的 trait 方法？
5. 为什么用户取消和仅 retry 取消是不同结果？
6. 为什么有界 channel 仍需要事件丢失/顺序决策？
7. 为什么 bash 执行既需要取消处理，也需要 `Drop` guard？
8. 为什么 v3→v4 迁移使用两遍处理，而不是加载整个文件？
9. 属性测试与大型示例表有什么区别？
10. 为什么 fixture 落到不同 parser 路径时，更快的 benchmark 可能无效？
11. 除了“在我 OS 上能用”，还需要什么证据？
12. 能否用契约而不是语法解释你的综合练习补丁？

如果你能结合 Tack 示例回答这些问题，就可以开始通过聚焦 issue 和 review 反馈继续成长。下一项能力不是更多语法，而是做出更小、证据更充分的修改。

---

## 附录 A：进阶命令地图

```sh
# 契约与实现
rg -n "pub trait Provider|struct RetryingProvider|impl Provider" crates
rg -n "terminal_event|retry_cancel|coalesced" crates/*/tests crates/*/src

# Async 与 retry 场景
cargo test -p tack-agent-core --test loop_tests rapid_stream_deltas_are_coalesced
cargo test -p tack-ai --test retry_tests retry_cancel_ends_backoff_with_last_error
cargo test -p tack-agent-core --test loop_tests cancel_mid_tool_batch_aborts_remaining_tool_calls_sequential

# Codec 与属性
cargo test -p tack-session --lib rejects_seq_zero_and_malformed_writes
cargo test -p tack-session --test jsonl_proptests
cargo test -p tack-protocol --test framing_proptests
cargo test -p tack-tools --lib count_lines_matches_simple_reference

# Feature 组合
cargo check -p tack-app --no-default-features
cargo check -p tack-app --features mermaid

# Benchmark（只针对受影响热路径）
cargo bench -p tack-session --bench session_parse
cargo bench -p tack-protocol --bench cbor_framing
cargo bench -p tack-ai --bench streaming_json
cargo bench -p tack-tui --bench render

# 可选 fuzzing（需要 nightly + cargo-fuzz）
cargo +nightly fuzz run session_line
```

## 附录 B：常见进阶失败模式

| 症状 | 可能缺少的推理 |
|---|---|
| 测试挂起而不是失败 | 缺少超时、最终结果或 sender 关闭 |
| 重构后 retry 行为变化 | 两个取消作用域被意外合并 |
| UI 显示过期或缺失文本 | 合并/顺序/delta 完整性未保持 |
| Consumer 停滞时内存增长 | 缺少背压或存在无界 clone 队列 |
| Future 取消后进程仍存活 | 清理只在正常 return 路径，缺少 drop guard |
| 旧会话无法打开 | 把兼容性读取/迁移路径当成可清理代码 |
| 迁移内存过高 | 全文件物化取代了流式设计 |
| 属性测试发现罕见边界 | 缺少最小化确定性回归测试 |
| Benchmark 提升不真实 | 工作被优化掉，或 fixture 不再走真实路径 |
| 只有 Windows CI 失败 | 硬编码路径/shell/进程假设，或未保护 `cfg` |
| 装饰器悄悄丢失行为 | 某个默认 trait 方法没有委托 |

## 附录 C：继续阅读 Rust 资料

在相应章节后查阅，不必提前全部读完：

- [Rust Book：泛型、trait 与生命周期](https://doc.rust-lang.org/book/ch10-00-generics.html)
- [Rust Book：智能指针](https://doc.rust-lang.org/book/ch15-00-smart-pointers.html)
- [Rust Book：无畏并发](https://doc.rust-lang.org/book/ch16-00-fearless-concurrency.html)
- [Rust Book：面向对象特性与 trait object](https://doc.rust-lang.org/book/ch18-00-oop.html)
- [Async Book](https://rust-lang.github.io/async-book/)
- [Tokio channel](https://tokio.rs/tokio/tutorial/channels)
- [Tokio select](https://tokio.rs/tokio/tutorial/select)
- [CancellationToken](https://docs.rs/tokio-util/latest/tokio_util/sync/struct.CancellationToken.html)
- [Proptest Book](https://proptest-rs.github.io/proptest/intro.html)
- [Criterion.rs](https://bheisler.github.io/criterion.rs/book/index.html)
- [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html)

每读完一章参考资料，就回到代码中找到 Tack 使用该概念的一个位置、它保护的一个不变量，以及不变量被破坏时会失败的一个测试。

准备应用这套流程时，继续阅读[《首个 PR 实战工作坊》](first-pr-workshop.zh-CN.md)，并把[《调试与故障定位手册》](debugging-guide.zh-CN.md)留在手边按症状排障。
