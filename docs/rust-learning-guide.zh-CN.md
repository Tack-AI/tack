# 用 Tack 学 Rust：新手项目实战教程

**[English](rust-learning-guide.md) | 简体中文**

本教程通过阅读和修改 Tack 中真实而小巧的代码来讲解 Rust。读者只要用任意语言写过一点代码即可，不需要 Rust、LLM、TypeScript 或 agent 框架基础。

本教程与以下文档互补，而不是取代它们：

- [新人上手指引](onboarding.zh-CN.md)：功能代码在哪里、运行时数据如何流动。
- [架构文档](architecture.zh-CN.md)：系统设计与不变量。
- [贡献指南](../CONTRIBUTING.md)：PR 流程与 CI 规则。
- [兼容性政策](compatibility.zh-CN.md)：哪些外部格式绝不能被轻易破坏。

> **源码时效性说明：**本文刻意使用文件路径和符号名，不使用容易漂移的行号。标为“简化”的短代码片段省略了无关字段或分支，请始终以当前检出的源码为准。当前默认会话格式为 v4，并永久保留 v1～v4 的读取兼容性；本文使用 `SessionEntry` 的例子是在讲解共享类型模型，并不表示所有会话文件都是旧版 v3。

## 0. 怎样使用这份教程

不要试图从 `main.rs` 第一行开始顺序读完 Tack。建议使用下面的循环：

1. 在本文中**学习一个概念**。
2. 在仓库里**打开指定符号**。
3. **预测**一个小测试或程序的行为。
4. **运行它**，让编译器或测试纠正你的理解。
5. 用一两句话**把结果讲出来**。

第一次构建和本文所有练习都不需要 LLM API Key。Cargo 首次下载工具链和依赖时**可能需要网络**；但测试本身不得请求真实 provider 或远程服务。

### 学习路线

| 阶段 | Rust 概念 | Tack 文件 | 目标成果 |
|---|---|---|---|
| 1 | Cargo、函数、变量、基本类型 | `tack-tools/src/truncate.rs` | 构建并运行一个测试 |
| 2 | struct、enum、`match` | `tack-ai/src/types.rs`、`tack-agent-core/src/event.rs` | 看懂领域事件 |
| 3 | 所有权、借用、生命周期 | `tack-ai/src/stream.rs`、`tack-session/src/context.rs` | 看懂常见编译错误 |
| 4 | `Option`、`Result`、`?` | `tack-tools/src/read.rs`、`tack-session/src/manager.rs` | 追踪可失败代码 |
| 5 | 迭代器、泛型、trait | `tack-agent-core/src/tool.rs`、`tack-ai/src/provider.rs` | 理解扩展边界 |
| 6 | Serde 与模块 | `tack-session/src/entry.rs`、各 crate 的 `lib.rs` | 理解数据形状和导出 |
| 7 | async、channel、取消 | `tack-ai/src/stream.rs`、`tack-agent-core/src/agent_loop.rs` | 追踪一轮 agent 对话 |
| 8 | 测试与贡献流程 | `tack-agent-core/tests/loop_tests.rs` | 完成一个有测试的首次修改 |

可以按四周的节奏学习，但这些阶段是检查点，不是截止日期。不要一开始就钻 provider 适配器、TUI 渲染器或完整 agent loop；它们同时混合了太多概念。

---

## 1. 安装 Rust，拿到第一个绿色测试

### 1.1 认识工具链

通过 [rustup](https://rustup.rs/) 安装 Rust。你会接触到四个相关但不同的工具：

| 工具 | 职责 |
|---|---|
| `rustup` | 安装和选择 Rust 工具链 |
| `rustc` | 编译 Rust 源码，通常由 Cargo 调用 |
| `cargo` | 构建包、解析依赖、运行测试和二进制 |
| `rustfmt` / `clippy` | 格式化代码 / 检查可疑或不符合惯例的写法 |

在仓库根目录执行：

```sh
rustc --version
cargo --version
rustup show active-toolchain
```

`rust-toolchain.toml` 会自动选择仓库的开发工具链，并要求安装 `rustfmt` 和 `clippy`。下面三个版本概念并不相同：

- **工具链 channel**：当前检出代码实际使用的编译器（目前 `rust-toolchain.toml` 中为 `1.98.0`）。
- **MSRV**：`rust-version = "1.85"` 是 workspace 层面的最低语言/工具链兼容声明，不是日常开发必须使用的编译器版本。
- **Edition**：`edition = "2024"` 选择语言语义版本，不等于编译器版本。

不要随意修改它们。尤其要注意，部分依赖会让个别 crate 的实际最低版本更高，详见根目录 `Cargo.toml` 的注释。

### 1.2 优先使用成本低的反馈

完整 release 构建并不是最好的学习循环。先从一个 library 开始：

```sh
# 只类型检查一个 package，不链接最终应用。
cargo check -p tack-tools

# 构建测试二进制，运行名称包含该过滤字符串的测试。
cargo test -p tack-tools no_truncation_needed

# 运行二进制的帮助信息，不需要配置模型。
cargo run -p tack-app -- --help
```

`--` 用来分隔 Cargo 自己的参数和被运行程序的参数：

```sh
cargo run -p tack-app -- --help
#                     ^^ Cargo 在这里停止解析；--help 属于 tack。
```

第一次构建可能较慢，因为 Cargo 要下载并编译依赖；之后的增量构建会快很多。如果依赖已经缓存，并且明确希望离线检查，可以添加 `--offline`；不要假设一台全新机器能够离线构建。

常用构建 profile：

```sh
cargo build -p tack-app                         # dev：日常迭代最快
cargo build --profile release-fast -p tack-app # 本地优化构建
cargo build --release -p tack-app              # 发布风格构建
```

dev 二进制位于 `target/debug/tack`（Windows 为 `tack.exe`），release 二进制位于 `target/release/tack`。`release-fast` 用于本地优化构建；`release` 会启用成本更高的全程序优化。

### 1.3 配置编辑器

使用由 **rust-analyzer** 支持的编辑器（或 RustRover 的 Rust 支持）。对新手最有帮助的功能是：

- 跳转到定义；
- 查找引用；
- 显示推导出的类型；
- 在编辑器内显示编译诊断；
- 用“重命名符号”代替文本查找替换；
- 从编辑器运行单个 `#[test]`。

同时保留一个终端。编辑器索引很方便，但 Cargo 才是 CI 等价检查的事实来源。

**检查点：**`cargo test -p tack-tools no_truncation_needed` 通过。如果失败，先读第 14 章，不要急着改代码。

---

## 2. Cargo 心智模型：workspace、package、crate、target、module

这些术语不能混用：

- **workspace**：一组共享同一个 `Cargo.lock` 和 `target/` 的 package。
- **package**：包含 `Cargo.toml` 的目录，包名如 `tack-ai`。Cargo 用 `-p` 选择 package。
- **crate**：一个编译单元，即一个 library 或一个 binary。初学时可以暂时把 package 和 crate 看作近似一一对应，但一个 package 可以包含多个 target。
- **target**：Cargo 可以构建的对象，例如 `src/lib.rs`、`src/main.rs`、`examples/` 中的文件、`tests/` 中的集成测试或 benchmark。
- **module**：crate 内部的命名空间，通常由 `mod` 引入，经常对应一个 `.rs` 文件。

根目录 `Cargo.toml` 是**虚拟 workspace manifest**：它定义成员和共享依赖版本，但自身并不是 `tack` package。workspace 包含十个 library/application package，外加 `xtask` 自动化 package。

| Package | 面向新手的职责说明 |
|---|---|
| `tack-ai` | 共享模型类型、流式原语、provider trait 和适配器 |
| `tack-agent-core` | Agent 循环、事件、hook 和工具 trait |
| `tack-session` | 会话模型、上下文投影、持久化和迁移 |
| `tack-tools` | 内置工具，以及截断等小型纯工具函数 |
| `tack-app` | `tack` 二进制与所有运行模式的组装 |
| `tack-tui` | 终端渲染组件 |
| `tack-protocol` | 远程会话 schema 与分帧 |
| `tack-ext` | 扩展协议与进程宿主 |
| `tack-ext-sdk` | 扩展的 Rust SDK |
| `tack-ext-wasm` | 沙箱化 WASM 扩展载体 |
| `xtask` | 仓库自动化，不是运行时 library |

crate package 会像这样继承共享设置：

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

由此可以得到几个重要结论：

1. `cargo test -p tack-agent-core` 比 `cargo test --workspace` 范围更小、速度更快。
2. `tack-ai = { path = "crates/tack-ai" }` 这样的内部路径把 workspace 内的 package 连接起来。
3. `Cargo.lock` 已提交，CI 使用 `--locked`。修改依赖或 workspace 版本时，必须有意识地更新 lockfile。
4. Workspace lint 禁止 `unsafe_code`，并禁止生产代码中的 `clippy::unwrap_used`；测试模块可以显式重新允许 `unwrap_used`。

试试这些只读 Cargo 查询：

```sh
cargo metadata --no-deps --format-version 1
cargo tree -p tack-agent-core
cargo test -p tack-tools -- --list
```

`metadata` 输出很长，可以选择用 JSON 工具继续处理。这里最重要的习惯是：命令行为出乎意料时，先问“我到底在构建哪个 package、哪个 target？”

---

## 3. 从真实工具函数学函数、值和表达式

打开 `crates/tack-tools/src/truncate.rs`，找到 `format_size`：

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

这个小函数包含很多知识：

- `pub` 把 item 从模块中导出。
- `fn format_size(bytes: usize) -> String` 声明一个参数，并返回拥有所有权的字符串。
- `usize` 是目标平台上用于索引和大小的无符号整数。
- `format!` 构造 `String`；`{bytes}` 按名称捕获局部变量，`{:.1}` 保留一位小数。
- `as f64` 显式把整数转换成浮点数。
- Rust 是面向表达式的语言。最后的 `if` 表达式没有分号，因此它的值就是返回值；加上分号会丢弃这个值，并导致类型错误。

再对比 `count_lines`：

```rust
pub fn count_lines(content: &str) -> usize {
    if content.is_empty() {
        return 0;
    }
    let newlines = content.as_bytes().iter().filter(|&&b| b == b'\n').count();
    newlines + usize::from(!content.ends_with('\n'))
}
```

这里的新知识是：

- `&str` 是借用的字符串视图，函数不会取得其所有权。
- `return 0;` 是提前返回；最后一行是正常路径的尾表达式。
- `let` 创建绑定，绑定默认不可变。
- `!` 对布尔值取反；`usize::from(bool)` 将 `false → 0`、`true → 1`。
- 方法链 `as_bytes().iter().filter(...).count()` 在 `count()` 这样的消费者驱动之前是惰性的。

### 基本类型词汇表

| Rust | 含义 | 示例 |
|---|---|---|
| `bool` | 布尔值 | `true` |
| `u32`、`u64`、`usize` | 无符号整数 | `100_000usize` |
| `i32`、`i64` | 有符号整数 | `-42i32` |
| `f64` | 浮点数 | `0.5` |
| `char` | 一个 Unicode 标量值 | `'中'` |
| `String` | 拥有所有权、可增长的 UTF-8 文本 | `String::from("hi")` |
| `&str` | 借用的 UTF-8 文本 | `"hi"` 或 `s.as_str()` |
| `Vec<T>` | 拥有所有权的可增长序列 | `vec![1, 2]` |
| `&[T]` | 借用的序列切片 | `&values[..]` |
| `(A, B)` | 元组 | `(200, "ok")` |
| `()` | unit，表示没有有用值 | `println!("x")` 返回它 |

只有需要重新绑定或修改时才使用 `mut`：

```rust
let mut text = String::from("hello");
text.push_str(" world"); // 为这次操作可变借用 `text`。
let answer = 42;        // 不修改，因此不需要 `mut`。
```

### 独立语法练习

在**仓库之外**创建 `tack_rust_lab.rs`，粘贴下面代码，执行 `rustc tack_rust_lab.rs`，然后运行 `./tack_rust_lab`（Windows 为 `tack_rust_lab.exe`）：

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

每次只改一个地方：删掉 `mut`、在 `if` 表达式后加分号，或把返回类型改成 `&str`。先完整阅读编译错误，再撤销修改。这是刻意利用编译器驱动的学习。

---

## 4. Struct、enum 与穷尽模式匹配

Rust 用 struct 表示记录，用 enum 表示“若干个互斥可能值中的一个”。

### 4.1 Struct 与自动生成的实现

`tack-agent-core/src/tool.rs` 中的 `AgentToolResult` 是一条记录：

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

`#[derive(...)]` 要求编译器生成常见 trait 的实现：

- `Clone`：支持显式 `.clone()`；
- `Debug`：支持 `{:?}` / `{value:#?}` 格式化；
- `PartialEq`、`Eq`：支持相等比较；
- `Default`：支持 `Type::default()`；
- `Serialize`、`Deserialize`：支持 Serde 转换；
- `JsonSchema`：支持 Schemars 生成 JSON Schema。

derive 不是继承，也不会添加字段；它实现的是 trait 定义的行为。

用命名字段构造值，再用字段访问：

```rust
let result = AgentToolResult::text("done");
assert!(!result.terminate);
assert_eq!(result.usage, None);
```

`AgentToolResult::text` 没有 `self` 参数，因此是**关联函数**；`is_terminal(&self)` 这样的方法则用点语法调用。常见 receiver 形式将在第 5 章介绍。

### 4.2 Enum 是携带数据的互斥选择

`tack-ai/src/types.rs` 中的 `StopReason` 只有无字段变体：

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

同一个文件中的 `Message` 使用元组式变体，每个变体携带不同 struct：

```rust
#[serde(tag = "role")]
pub enum Message {
    System(SystemMessage),
    User(UserMessage),
    Assistant(AssistantMessage),
    ToolResult(ToolResultMessage),
}
```

`tack-agent-core/src/event.rs` 中的 `AgentEvent` 展示了 struct 风格的 enum 变体：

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
    // 本片段省略其他变体。
}
```

### 4.3 `match`、`if let`、`let else` 与 `matches!`

当每一种选择都重要时使用 `match`。match 必须穷尽所有情况：给 enum 新增变体后，没有处理它的 match 会编译失败。

```rust
let label = match reason {
    StopReason::Stop => "finished",
    StopReason::ToolUse => "needs tools",
    StopReason::Error | StopReason::Aborted => "stopped unsuccessfully",
    _ => "not a final answer",
};
```

`_` 通配符覆盖尚未列出的全部情况。如果新增变体必须迫使开发者重新审视设计，应优先列出显式分支；只有确实可以忽略剩余情况时才用 `_`。

其他形式分别适合不同目的：

```rust
// 从一个 struct 风格变体借用字段，忽略无关变体。
if let AgentEvent::ToolExecutionEnd { tool_name, .. } = &event {
    println!("tool: {tool_name}");
}

// 布尔判断，通常比只有一个分支的 match 更清晰。
let terminal = matches!(reason, StopReason::Stop | StopReason::ToolUse);

// 模式不匹配时提前退出（现代稳定 Rust 语法）。
let Some(api_key) = options.api_key.as_deref() else {
    return Err("missing API key".to_string());
};
```

`..` 表示“忽略剩余字段”；`|` 组合多个模式；`&event` 表示借用而不是移动 event。

**阅读练习：**找到 `AgentEvent::tag`，解释为什么它的返回类型可以是 `&'static str`，以及新增变体却不更新 `match` 会发生什么。

---

## 5. 所有权、借用与生命周期

所有权是 Rust 在没有垃圾回收器的情况下管理资源生命周期的方式。把它当作一小组规则学习，而不是魔法：

1. 每个值都有所有者。
2. 对非 `Copy` 值，赋值或按值传参通常会**移动**它。
3. 所有者离开作用域时，值会被 drop。
4. 可以同时有多个共享引用 `&T`，或一个独占引用 `&mut T`，但不能让不兼容的引用组合同时有效。
5. 引用绝不能比它指向的值活得更久。

### 5.1 Move、Copy、Clone 与借用

```rust
let a = String::from("hello");
let b = a;
// println!("{a}"); // 错误：`a` 已移动进 `b`。
println!("{b}");
```

`String` 拥有堆上的数据。如果只复制指针和长度，就会产生两个所有者并导致二次释放，所以 Rust 选择移动。整数、`bool`、`char` 和许多无字段 enum 等小型标量实现了 `Copy`，行为不同。

应根据语义选择修复方式，而不是看哪种方式最快让编译器闭嘴：

```rust
fn print_length(value: &String) -> usize {
    value.len()
}

let original = String::from("hello");
let len = print_length(&original); // 借用：original 之后仍可使用。
let copy = original.clone();       // 显式创建独立的深拷贝。
assert_eq!(len, copy.len());
assert_eq!(original, "hello");
```

在真实 API 中，只读文本参数通常应优先使用 `&str`，而不是 `&String`：

```rust
fn print_length_better(value: &str) -> usize {
    value.len()
}
```

它既能通过 deref coercion 接受 `&String`，也能接受字符串字面量。

| 语法 | 含义 | 典型用途 |
|---|---|---|
| `value: T` | 取得所有权 | 存储或转换值 |
| `value: &T` | 共享借用 | 只读、不消费 |
| `value: &mut T` | 独占借用 | 修改但不转移所有权 |
| `self` | 消费 receiver | 一次性操作 |
| `&self` | 借用 receiver | 查询 |
| `&mut self` | 可变借用 receiver | 更新状态 |
| `.clone()` | 按 `Clone` 的定义产生新值 | 经常是显式深拷贝 |
| `Arc<T>` | 原子引用计数的共享所有权 | 跨 task/线程共享状态 |

`Arc` 不是万能的 clone 替代品，也不会自动让修改变得安全。`Arc<Mutex<T>>` 把共享所有权和内部可变性组合起来；Tack 在若干运行时边界使用了它。

### 5.2 为什么 `EventSender::end` 接收 `self`

在 `tack-ai/src/stream.rs` 中：

```rust
pub fn end(mut self, result: R) {
    if let Some(tx) = self.result.take() {
        let _ = tx.send(result);
    }
}
```

按值接收 `self` 会**消费** sender。调用 `end` 后，调用方不可能再意外使用它。`Option::take` 会用 `None` 替换原来的 `Some(sender)`，并移动出旧值。这里所有权不仅管理内存，还在类型层面保证了状态机约束。

类似地，`EventStream::result(self)` 在等待 oneshot 最终结果时消费 stream。在此之前，代码通常调用只需要 `&mut self` 的 `stream.next().await`。

### 5.3 生命周期描述借用关系

大多数新手代码不需要显式生命周期标注。在 `tack-session/src/entry.rs` 中，这个方法返回的借用与 `self` 绑定：

```rust
pub fn parent_id(&self) -> Option<&str> {
    match self {
        SessionEntry::Message { parent_id, .. }
        | SessionEntry::ModelChange { parent_id, .. }
        // 省略其他变体。
        => parent_id.as_deref(),
    }
}
```

这个简化片段省略了分支，不要用它覆盖真实方法。其完整签名等价于：

```rust
fn parent_id<'a>(&'a self) -> Option<&'a str>;
```

返回的字符串切片不能超过拥有其 `String` 的 `SessionEntry` 的存活时间。这描述的是**生命周期关系**，不是要求手动延长值的寿命，也不一定等同于变量的词法作用域。

下面会出现常见生命周期错误：

```rust
fn dangling() -> &String {
    let value = String::from("hello");
    &value // 错误：`value` 在函数结束时被 drop。
}
```

可以返回 `String` 来转移所有权，或改为借用生命周期足够长的参数。

### 5.4 修改与迭代器

```rust
let mut names = vec![String::from("read"), String::from("edit")];
names.push(String::from("write"));

for name in &names {          // 借用每个 String。
    println!("{name}");
}

names[0].push_str("_file");   // 共享循环结束后可变索引。

for name in names {           // 消费 Vec，拥有每个 String。
    println!("{name}");
}
// `names` 已移动，这里不能再使用。
```

经验规则：`iter()` 产生 `&T`，`iter_mut()` 产生 `&mut T`，对拥有所有权的集合调用 `into_iter()` 产生 `T`。最后一种循环写法常常隐藏了 `into_iter()`。

### 5.5 常见借用检查器诊断

| 错误 | 通常含义 | 首先问自己的设计问题 |
|---|---|---|
| E0382：使用已移动的值 | 非 `Copy` 值已被消费 | API 应该借用、克隆还是消费？ |
| E0502 / E0506 | 共享与可变借用重叠，或借用的值被移动 | 能否缩短借用作用域？ |
| E0106：缺少生命周期 | 返回/输出引用的来源不明确 | 哪个输入拥有返回的数据？ |
| E0597：存活时间不够 | 被引用者先于引用销毁 | 返回所有权或重构作用域 |
| E0277：不满足 trait bound | 类型缺少 `Clone`、`Debug`、`Send` 等 | 实现/derive 它，还是修改约束或设计？ |
| E0308：类型不匹配 | 例如 `String` 与 `&str` 不同 | 查看准确的 expected 和 found 类型 |

不要条件反射地添加 `.clone()`、`'static`、`Arc` 或 `unsafe`。先画出谁拥有值、谁只观察值。Workspace 禁止 unsafe Rust。

---

## 6. 用 `Option` 和 `Result` 表达缺失与失败

Rust 没有普通意义上的 `null`。缺失和失败都是调用方必须处理的类型。

### 6.1 `Option<T>`：值可能不存在

```rust
pub enum Option<T> {
    Some(T),
    None,
}
```

`tack-tools/src/read.rs` 的图片类型检测在 `Option` 上使用了 `?`：

```rust
fn detect_image_mime_type(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    IMAGE_MIME_TYPES
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|(_, m)| *m)
}
```

`path.extension()?` 可以理解为：“有扩展名就继续，否则立刻从当前函数返回 `None`。”后面的 `to_str()?` 用同样方式处理非 UTF-8 扩展名。返回的 MIME 字符串是 `&'static str`，因为它来自字符串字面量表，而不是来自 `path`。

常用适配器：

| 表达式 | 结果 |
|---|---|
| `opt.map(f)` | 转换 `Some` 中的值，保留 `None` |
| `opt.and_then(f)` | 串联一个本身返回 `Option` 的函数 |
| `opt.as_deref()` | 例如 `Option<String>` → `Option<&str>` |
| `opt.unwrap_or(default)` | 使用立即求值的默认值 |
| `opt.unwrap_or_else(f)` | 仅在 `None` 时计算默认值 |
| `opt.ok_or_else(|| err)` | 转换为 `Result`，惰性构造错误 |
| `opt?` | 在返回 `Option` 的函数中提前返回 `None` |

不要用 `unwrap()` 代替对缺失情况的设计。生产代码的 Clippy 配置禁止它；测试中为了精简 fixture 可以显式允许。

### 6.2 `Result<T, E>`：操作可能失败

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

`?` 会提前返回错误；当函数错误类型支持相应的 `From` 转换时，它还能自动转换错误。`map_err` 用来增加上下文或转换错误类型。成功路径最后仍需写成 `Ok(n)`。

Tack 在不同层使用不同错误方式：

- 专注 I/O 的函数使用 `std::io::Result<T>`；
- 会话管理用 `thiserror` 定义结构化的 `SessionError` enum；
- 应用边界使用 `anyhow::Result<T>` 和 `.context(...)`；
- 工具契约使用 `Result<AgentToolResult, String>`；
- **provider 失败使用带内错误**：发送 `AssistantMessageEvent::Error`，最终结果带 `StopReason::Error`，而不是从流中“抛异常”。

以下是 `tack-session/src/manager.rs` 中 `thiserror` 示例的简化版：

```rust
#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("entry not found: {0}")]
    EntryNotFound(String),
}
```

`#[from]` 让 `?` 能把 I/O 错误转换为 `SessionError::Io`。enum 保留了可供程序匹配的错误类别，而不是立刻把所有错误格式化成字符串。

### 6.3 Panic 不是常规错误处理

`panic!`、越界索引和 `unwrap()`/`expect()` 都可能 panic。文件不存在、输入非法等预期内的运行时失败应使用 `Result`。如果某个内部不变量被违反就一定是程序员 bug，那么带文档说明的 `expect` 可能合理。例如 `EventStream::result` 明确要求每个 producer 都提供最终结果。

`Option::transpose` 也值得认识：

```rust
let parsed: Option<Result<u32, _>> = Some("42".parse::<u32>());
let flattened: Result<Option<u32>, _> = parsed.transpose();
```

它把 `Option<Result<T, E>>` 转成 `Result<Option<T>, E>`。当可选输入“只有存在时才需要解析”时，Tack 会使用它。

---

## 7. 集合、迭代器、闭包与 UTF-8

### 7.1 按访问方式选择集合

| 集合 | 用途 |
|---|---|
| `Vec<T>` | 有序序列、push 和索引访问 |
| `HashMap<K, V>` | 不要求顺序的快速键查找 |
| `HashSet<T>` | 成员判断和去重 |
| `BTreeMap<K, V>` | 需要确定性排序迭代的键查找 |
| `&[T]` | 借用的只读序列视图 |

`tack-session/src/context.rs` 中的 `build_session_path` 综合运用了这些知识。它的开头是：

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
    // 沿 parent 向上走，把 entry 克隆进拥有所有权的路径，最后反转。
    // ...
}
```

逐项分析类型：

- 输入是借用，输出拥有克隆后的 `SessionEntry`。
- map 的键和值都借用自 `entries`，因此 map 不能超过它们存活。
- `|e| (e.id(), e)` 是生成键值元组的闭包。
- `collect()` 根据目标 `HashMap` 类型选择实现。
- 这里 `HashMap::get` 返回 `Option<&&SessionEntry>`；`.copied()` 复制外层引用，得到 `Option<&SessionEntry>`，不会深拷贝 entry。
- `.or_else(|| entries.last())` 只在需要时计算 fallback。

真实函数还使用 `while let Some(parent_id) = ...`、`HashSet` 检测 parent 环、`push` 和 `reverse`。掌握基础知识后，它很适合作为第二轮阅读练习。

### 7.2 迭代器适配器是带类型的流水线

`tack-ai/src/types.rs` 中 `AssistantMessage::tool_calls` 返回迭代器：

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

`filter_map` 同时完成筛选和转换。`impl Iterator<Item = ...>` 表示“某种具有这些 item 类型的具体迭代器”；调用方不必写出复杂的适配器类型就能消费它。返回的所有借用都与 `&self` 绑定。

常见消费者：

```rust
let count = message.tool_calls().count();
let names: Vec<&str> = message.tool_calls().map(|(_, name, _)| name).collect();
let has_read = message.tool_calls().any(|(_, name, _)| name == "read");
```

不要写了适配器就以为工作已经执行：`map` 和 `filter` 是惰性的，`collect`、`count`、`any` 和 `for` 循环才会驱动执行。

### 7.3 Rust 字符串是 UTF-8 字节，不是字符数组

```rust
let text = "中a";
assert_eq!(text.len(), 4);          // 字节数：3 + 1。
assert_eq!(text.chars().count(), 2); // Unicode 标量值数量。
```

不能按任意字节索引安全地切割 `&str`。Tack 的 `truncate_str_to_bytes_from_end` 特意使用 `is_char_boundary`，避免产生非法 UTF-8。`chars().count()` 也不一定等于用户肉眼看到的字素簇数量，因此应根据行为需求选择指标，不要笼统地把某一种都称为“字符长度”。

---

## 8. 泛型、trait 与动态分发

### 8.1 泛型在不擦除类型的情况下复用结构

`tack-ai/src/stream.rs` 中 `EventStream<T, R>` 有两个类型参数：

```rust
pub struct EventStream<T, R> {
    rx: EventRx<T>,
    result: oneshot::Receiver<R>,
}

pub fn event_stream<T, R>() -> (EventSender<T, R>, EventStream<T, R>) {
    // 构造 channel 并返回两端。
    // ...
}
```

`T` 是增量事件类型，`R` 是最终结果类型。类型别名让 provider 契约更易读：

```rust
pub type AssistantMessageEventStream =
    EventStream<AssistantMessageEvent, AssistantMessage>;
```

`AgentToolResult::text(text: impl Into<String>)` 这样的泛型函数接受任何能转换为 `String` 的类型。参数位置的 `impl Trait` 是 trait bound 的便捷写法，并不表示参数是动态类型。

### 8.2 Trait 定义共享行为

`AgentTool` 的简化视图如下：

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

没有方法体的是必须实现的方法；`execution_mode` 有默认实现。具体工具通过 `impl AgentTool for ReadTool` 实现 trait。`Send + Sync` 是应用并发边界需要的 auto trait 约束，不是通常需要手动实现的方法。

Trait 也让测试可以替换基础设施。`loop_tests.rs` 定义了实现 `Provider` 的 `ScriptedProvider` 和实现 `AgentTool` 的 `MockTool`，所以 agent loop 测试不需要真实模型或文件系统命令。

### 8.3 静态分发与 trait object

比较仓库中的两个签名：

```rust
pub fn tool_definition(tool: &dyn AgentTool) -> tack_ai::ToolDefinition;
pub fn provider_for(model: &Model) -> Option<Arc<dyn Provider>>;
```

`dyn AgentTool` 和 `dyn Provider` 是 **trait object**。它们让一个集合或配置通过统一接口容纳不同具体实现：

```rust
Vec<Arc<dyn AgentTool>>
Arc<dyn Provider>
```

| 形式 | 分发方式 | 适用场景 |
|---|---|---|
| `T: Trait` 泛型 | 通常静态分发，编译器知道具体类型 | 保留最多类型信息和优化机会 |
| 参数 `impl Trait` | 泛型简写 | 接受多种具体类型 |
| 返回值 `impl Trait` | 每个函数隐藏一种具体返回类型 | 返回迭代器/future 适配器 |
| `&dyn Trait` | 动态分发 | 异构实现的借用 |
| `Arc<dyn Trait>` | 动态分发加共享所有权 | 长寿命的共享 provider/tool |

`dyn` 不是“更不安全”，它有 vtable 调用和 object safety 规则。Provider trait 的 `complete` 方法展示了显式装箱 future：

```rust
std::pin::Pin<Box<dyn Future<Output = AssistantMessage> + Send + 'a>>
```

现在不需要背下这个类型。先理解它擦除了 future 的具体类型，同时保留输出类型、`Send` 约束和生命周期。`async_trait` 会为 async trait 方法做相关的装箱工作。

**小型本地练习：**在仓库外定义带 `fn summary(&self) -> String` 的 `Summary` trait，为两个 struct 实现它，把 `Box<dyn Summary>` 放进 vector 并逐个打印。然后改用泛型函数 `fn print_summary(value: &impl Summary)`，观察为什么单个异构 vector 不再适合这种写法。

---

## 9. 模块、可见性与代码导航

每个 package 的 library 根是 `src/lib.rs`，binary 根是 `src/main.rs`。在 `tack-ai/src/lib.rs` 中：

```rust
pub mod provider;
pub mod stream;
pub mod types;

pub use provider::{Provider, StreamOptions};
pub use stream::{AssistantMessageEvent, EventStream, event_stream};
pub use types::*;
```

- `mod types;` 声明私有模块。
- `pub mod types;` 让模块路径可以公开访问。
- `pub use` 把选中的 item 重新导出到 crate 根部。
- `pub(crate)` 只在当前 crate 内公开。
- 没有 `pub` 的 item 按 Rust 的可见性规则，仅对当前模块及后代可见。

crate 内，`crate::types::...` 从该 crate 根部开始；`super::...` 向上一级模块。另一个 package 使用 crate 名访问，例如 `tack_ai::Model`；代码中 package 名的连字符会变成下划线。

不要认为更长的 `pub use` 列表一定是更好的设计。re-export 提供了便利的公共词汇，但 Tack 的内部 Rust crate API 不承诺稳定 semver；外部兼容承诺针对有文档的二进制、会话和协议接口。

### 可重复的符号阅读流程

要研究“read 工具调用怎样到达 agent loop？”：

```sh
rg -n "trait AgentTool|impl AgentTool for ReadTool" crates
rg -n "execute_tool_calls|AgentToolResult" crates/tack-agent-core
rg -n "ToolExecution(Start|End)" crates/tack-app crates/tack-agent-core
```

然后使用跳转到定义和查找引用做精确导航。按这个顺序阅读：

1. 函数签名和文档注释；
2. 输入与输出类型；
3. 提前返回和错误路径；
4. 主要成功路径；
5. 直接测试；
6. 调用方，从而理解 API 为什么这样设计。

不要为了找一个符号而通读整个大文件。先搜索，再阅读聚焦的小范围。

---

## 10. Serde：Rust 类型与稳定外部数据

Serde derive 在 struct/enum 与 JSON 等格式之间转换。Tack 还使用 Schemars 暴露工具参数 schema。

### 10.1 字段与 enum 的表示方式

Tack 中常见的属性包括：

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

第一个类型是教学示例，enum 则对应 `tack-ai/src/types.rs`。真实类型经常组合使用：

- `#[serde(rename = "parentId")]`：指定精确的外部字段名；
- `#[serde(rename_all = "camelCase")]`：统一字段/变体命名；
- `#[serde(skip_serializing_if = "Option::is_none")]`：省略不存在的可选字段；
- `#[serde(default)]`：反序列化时容忍字段缺失；
- `#[serde(tag = "type")]` 或 `tag = "role"`：内部标签 enum；
- `#[serde(untagged)]`：不依赖标签，而根据形状判断变体。

即使 Rust 字段类型看起来没变，修改一个属性也可能改变持久化或线上格式。

### 10.2 兼容性是硬约束

新会话默认使用事务式 JSONL v4。旧版 v3 写入仍作为显式兼容路径保留，v1～v4 的读取/迁移支持永久保留。`SessionEntry` 和相关类型与这些存储机制并存，不能假设所有会话文件都是同一种历史形状。

修改任何序列化类型、CLI 标志、RPC/ACP 数据或协议前：

1. 阅读 [compatibility.zh-CN.md](compatibility.zh-CN.md)；
2. 找到已有的 round-trip、fixture 和迁移测试；
3. 设计增量兼容修改或迁移路径；
4. 更新规范性协议/兼容文档；
5. 同时测试旧数据和新数据。

作为第一个 Rust 练习，应给现有序列化行为增加测试，而不是修改格式：

```sh
cargo test -p tack-session context_edit_json_shape_matches_upstream
```

典型 round-trip 测试具有以下形状：

```rust
let encoded = serde_json::to_value(&value)?;
let decoded: ExpectedType = serde_json::from_value(encoded)?;
assert_eq!(decoded, value);
```

应使用实际测试的错误处理策略和 fixture 类型；这段代码只是模式示例，不是要求添加公共依赖或修改生产数据。

---

## 11. Async Rust 与 Tack 的事件流

### 11.1 `async` 创建 future，`.await` 驱动它

`async fn` 不是简单地启动一个新的操作系统线程。调用它会产生 `Future`；executor 轮询这个 future，当工作暂时无法推进时，`.await` 会让出执行权。

Tack 在 `tack-app/src/main.rs` 中显式构建多线程 Tokio runtime，再运行 `async_main`。Library 代码通常避免自行创建全局 runtime。

```rust
async fn load_text(path: &std::path::Path) -> std::io::Result<String> {
    tokio::fs::read_to_string(path).await
}
```

前面的错误处理知识依然适用：`.await` 等待结果，但不会自动处理 `Result::Err`。如果 future 返回 `io::Result<String>`，而调用方应该传播失败，就写 `tokio::fs::read_to_string(path).await?`。

### 11.2 两种 channel，两种职责

`EventStream<T, R>` 组合了：

- Tokio **mpsc** channel，传递零个或多个增量 `T` 事件；
- Tokio **oneshot** channel，传递恰好一个最终 `R` 结果。

```text
producer task                         consumer
    | push(event) ------------------> | next().await -> Some(event)
    | push(event) ------------------> | next().await -> Some(event)
    | end(result) ------------------> | next().await -> None
                                      | result().await -> R
```

Provider stream 使用无界事件 receiver；agent loop 使用有界 receiver，并采用背压/合并，避免 UI 停滞时无限累积部分消息克隆。有界与无界是内存和背压设计决策，不只是 API 细节。

Provider 契约要求请求/运行时失败也作为流数据：

```text
AssistantMessageEvent::Error
+ 最终 AssistantMessage { stop_reason: StopReason::Error, ... }
```

每个 producer 都必须以 `Done`/`Error` 结束并提供最终结果。这个不变量让 consumer 能确定地结束，而不是一直挂起。

### 11.3 一个可以实际添加的 async 测试

作为可选学习练习，临时把下面模块添加到 `crates/tack-ai/src/stream.rs` 末尾。它只测试本地 channel，不访问网络：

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

运行：

```sh
cargo test -p tack-ai --lib stream_tour_delivers_events_then_one_result
```

顺序之所以如此，是因为 `end(self)` 在发送最终 oneshot 值后消费并 drop sender。事件 sender 被 drop 后事件 channel 关闭，但已经排队的事件仍然可取，取完后 `next()` 才返回 `None`。如果这个测试有长期价值，可以作为聚焦的 test-only 贡献保留；不要在同一个新手 PR 中顺便修改 stream 的生产行为。

### 11.4 Task、所有权与取消

经常会看到：

```rust
tokio::spawn(async move {
    // 在这里拥有捕获值并执行工作。
});
```

`move` 把捕获的值转移进 async block。对于通常要求 `'static` 的 spawned task，这往往是必要的。跨 task 共享的值常用 `Arc`；可变状态则需要合适的同步设计。

`CancellationToken` 表示协作式取消。token 不会神奇地停止任意代码：流式循环、sleep 和进程包装器必须主动观察它。Tack 每个 prompt turn 使用一个 token，并另外支持 retry 作用域的取消。

对跨 `.await` 持锁要格外小心：在挂起点一直持有同步 mutex guard，可能意外串行化任务或引起 `Send` 问题。应观察真实代码如何在 await 前限定 guard 作用域，不要盲目复制锁的写法。

---

## 12. 测试：学习项目最快且安全的方式

### 12.1 测试 target

| 类型 | 常见位置 | 用途 |
|---|---|---|
| 单元测试 | `src/*.rs` 内的 `#[cfg(test)] mod tests` | 私有 helper 和聚焦逻辑 |
| 集成测试 | `crates/<package>/tests/*.rs` | 公共 API 和多组件行为 |
| Async 测试 | `#[tokio::test]` | Future、channel 和 agent loop |
| Fixture/replay 测试 | `tests/` 加已提交数据 | 不依赖真实服务验证 provider/协议行为 |
| 属性测试 | `proptest` 模块 | 对生成输入验证不变量 |

`#[cfg(test)]` 只在测试编译时包含代码。`use super::*` 导入父模块的 item。`#[test]` 注册同步测试；`#[tokio::test]` 为 async 测试提供 Tokio runtime。

先运行聚焦测试：

```sh
# 按子串运行一个单元测试。
cargo test -p tack-tools --lib no_truncation_needed

# 一个 session context 单元测试。
cargo test -p tack-session --lib path_walks_leaf_to_root

# 指定集成测试 target 中的一个测试。
cargo test -p tack-agent-core --test loop_tests multi_turn_tool_use

# 一个 package 的 library 测试。
cargo test -p tack-tools --lib

# 只列出测试名，不运行。
cargo test -p tack-agent-core --test loop_tests -- --list

# 显示测试中的 println!/dbg! 输出。
cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
```

`--` 前选择 package/target/filter；测试 harness 参数放在 `--` 后。过滤条件通常是子串，不是 shell glob。

### 12.2 第一次修改：只增加测试

打开 `crates/tack-tools/src/truncate.rs`，找到已有的 `mod tests`，把下面的测试加到其他行数/截断测试附近：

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

运行：

```sh
cargo test -p tack-tools --lib count_lines_learning_cases
```

然后故意把某个预期值 `2` 改成 `3`，再运行一次。观察：

- 测试名称；
- 断言的 left 和 right；
- 自定义的 `input=...` 上下文；
- 源码位置。

恢复正确预期值，再运行至通过。最后运行全部 `tack-tools` library 测试，检查是否影响其他行为：

```sh
cargo test -p tack-tools --lib
```

这就是完整的 red → green → 回归检查循环，而且不需要修改生产行为。这样的聚焦 test-only 修改很适合第一次提交；不需要新增工具、provider、协议或设置键。

### 12.3 断言与 fixture

- `assert!(condition)` 检查布尔条件。
- `assert_eq!(left, right)` 比较两个值，失败时打印双方。
- `assert_ne!` 检查不等。
- 当失败输入不够明显时，添加最后的自定义消息。
- 文件系统测试使用 `tempfile`，不要写进仓库。
- 使用确定性 fixture 和 mock provider；测试不得访问网络或依赖个人凭据。

`tack-agent-core/tests/loop_tests.rs` 中的 mock provider 是**有状态的**：它保存一组预先编排的 assistant message。这很重要，因为工具调用后 agent 可能继续请求下一条响应。如果 mock 永远返回同一个工具调用，就可能制造无限 agent 循环，而不是有用的测试。

### 12.4 把 `multi_turn_tool_use` 当成完整场景阅读

在 `crates/tack-agent-core/tests/loop_tests.rs` 中依次跟踪：

1. `ScriptedProvider::with_scripts` 准备“先工具调用、后最终文本”的两条响应。
2. `MockTool` 记录调用并返回 `AgentToolResult`。
3. `agent_loop(...)` 接收 prompt、context、配置和取消 token。
4. `collect_events` 先消费增量事件，再取得最终结果。
5. 断言检查 mock 调用、发出的事件标签和新消息。

这一个测试串联了 trait、struct/enum、所有权、`Arc<Mutex<_>>`、async、channel 和迭代器。每学完一章都重读一次，它会越来越清晰。

---

## 13. 更大的练习：只读文本统计工具

只有在 test-only 练习全部通过后再做。第一版保持本地、不要注册，这样就不会改变模型可见的工具集合。

### 目标

设计 `TextStatsTool`：接收文本，返回行数、字节数和 Unicode 标量值数量。不需要文件系统、shell、HTTP 或模型调用。

### 先设计再编码

1. 定义包含 `text: String` 的 `TextStatsParams`，derive `Deserialize` 和 `schemars::JsonSchema`。
2. 参考 `ReadTool` 和 `MockTool` 实现 `AgentTool`。
3. 在 `parameters_schema` 中复用 package 的 schema helper 模式。
4. 在 `execute` 中用 `serde_json::from_value` 反序列化 `params`，用 `map_err` 把非法输入转换成清楚的 `Err(String)`。
5. 计算：
   - 与 `count_lines` 语义一致的行数；
   - 用 `text.len()` 得到字节数；
   - 用 `text.chars().count()` 得到标量值数量。
6. 用 `AgentToolResult::text(...)` 返回确定性格式化的结果。
7. 测试空文本、ASCII、尾随换行和 CJK 文本。

注册前先回答：

- 是否应该 `Parallel`？（它不修改共享状态，所以默认值合适。）
- 哪些文本拥有所有权，哪些只是借用？
- `.len()` 计算字节还是字符？
- 非法 JSON 怎样转换成错误工具结果？
- 小型内存输入是否需要轮询取消 token？未来支持大输入时，协作式检查应放在哪里？

只有独立工具测试全部通过后，才考虑在 `tack-tools/src/lib.rs` 注册。注册会改变向模型宣告的工具，并可能要求 app 渲染、文档、兼容性审查和更广测试。它是产品变更，不只是 Rust 语法练习。

---

## 14. 调试：不要和编译器硬碰硬

### 14.1 从上到下阅读诊断

1. 用 `cargo check -p <package>` 获得快速反馈。
2. 从**第一个**主要错误开始；后面的错误可能只是连锁反应。
3. 精确阅读 “expected” 和 “found” 类型。
4. 查看带编号的源码标签和 help 建议，但理解后再采用。
5. 如果找不到方法，检查 import 和 trait 作用域：很多方法只有 `use some_crate::SomeTrait;` 后才可用。

示例：

```text
error[E0382]: borrow of moved value
→ 找到所有权在哪里移动；不要给每个中间值都加 clone。

error[E0599]: no method named `...` found
→ 检查 receiver 类型、模块可见性、import 和启用的 feature。

error[E0308]: mismatched types: expected `String`, found `&str`
→ 需要所有权时选择 `.to_string()`/`.into()`，或把 API 改为借用。

error: future cannot be sent between threads safely
→ 检查捕获类型，以及跨 `.await` 持有的 guard/引用。
```

### 14.2 检查值

`dbg!` 向 stderr 打印文件、行号、表达式和值，并返回原值：

```rust
let n = dbg!(count_lines("a\nb"));
assert_eq!(n, 2);
```

测试输出被捕获时，使用 `cargo test ... -- --nocapture`。普通应用诊断应使用已有的 `tracing` 基础设施，不要在 library 中留下零散打印。`RUST_LOG` 配置应用日志过滤；`RUST_BACKTRACE=1` 开启 panic backtrace：

```sh
RUST_BACKTRACE=1 cargo test -p tack-tools --lib no_truncation_needed -- --nocapture
RUST_LOG=tack_agent_core=debug cargo run -p tack-app -- --help
```

第二条命令不调用模型即可验证日志初始化；provider 级日志需要已配置模型，但本文练习不需要它。在 PowerShell 中，应使用 PowerShell 的环境变量语法，不要直接复制 POSIX 的 `NAME=value command` 形式。

### 14.3 测试行为与生产环境不同时

检查：

- 工作目录和环境变量；
- 启用的 Cargo feature 和选择的 target；
- 测试并行度与共享全局状态；
- mock 是否返回了终止事件/最终结果；
- async 测试是否等待一个 sender 永远不关闭的 channel；
- 测试是否意外依赖本机 CLI、凭据或网络。

给可能挂起的 async 操作设置超时。绝不能通过允许真实 provider 请求来“修复”挂起的 mock。

---

## 15. Tack 的质量与贡献流程

### 15.1 格式化和 lint

```sh
# 应用标准格式。
cargo fmt --all

# 按 CI 的方式检查格式。
cargo fmt --all -- --check

# 学习阶段先做聚焦 lint。
cargo clippy -p tack-tools --all-targets -- -D warnings

# 检查补丁和空白错误。
git diff --check
git diff
```

Workspace 禁止 `unsafe_code`，对缺少 `Debug` 实现发出警告，并禁止生产代码 `clippy::unwrap_used`。不要为了通过新手练习而添加大范围 lint allow。现有测试模块对 `unwrap_used` 的允许范围是有意收窄的。

### 15.2 按修改范围验证

| 修改 | 最低限度的有用检查 |
|---|---|
| 一个纯函数/测试 | 聚焦测试、package 测试、fmt、package clippy |
| Agent loop/工具行为 | 相关集成测试及受影响 package |
| 会话/协议数据 | 新旧 fixture、迁移和兼容性测试 |
| 平台相关 `cfg` 代码 | 尽可能在目标平台验证；CI 覆盖三大平台 |
| 热路径 | 修改前后运行对应 Criterion benchmark |
| `evals/` 内容 | `evals/selftest.sh` |

打开正式 PR 前，运行 `CONTRIBUTING.md` 中的 CI 等价检查：

```sh
cargo test --locked --workspace
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
cargo deny check # 如果安装了 cargo-deny；CI 会强制执行。
```

测试运行时必须保持离线。首次依赖解析/下载属于另外的安装步骤。

### 15.3 会影响 Rust 修改的仓库约定

- 一个 PR 只做一个逻辑变更，使用 Conventional Commits，例如 `test(tools): cover count_lines edge cases`。
- 用户可感知的修改记入 `CHANGELOG.md`；纯测试学习修改通常不属于用户可感知变更。
- 注释和 rustdoc 解释**为什么**，不只是复述代码做什么。
- 设置、hook、CLI 和 feature 文档与代码保持同步。
- `docs/` 下新增/修改文档时，同一变更中需要英文 canonical 和 zh-CN 版本。
- 未完成 `docs/compatibility.zh-CN.md` 所述迁移和兼容工作，不得修改持久化格式或线上协议。
- 不随意升级固定工具链或依赖。依赖/workspace 版本变化需要时，重新生成并提交 `Cargo.lock`。

---

## 16. 学完教程后的源码导读

按以下顺序阅读，每一站都带一个问题：

1. **`tack-tools/src/truncate.rs` —— `count_lines`、`format_size`、`truncate_head`。** 哪些参数是借用？哪里发生分配？测试覆盖什么？
2. **`tack-ai/src/types.rs` —— `ContentBlock`、`StopReason`、`AssistantMessage`、`Message`。** 与装满可选字段的大 struct 相比，enum 怎样更精确地建模消息？
3. **`tack-ai/src/stream.rs` —— `EventStream`、`event_stream`、`finish`。** 哪些方法消费所有权？为什么需要两种 channel？
4. **`tack-agent-core/src/tool.rs` —— `AgentToolResult`、`AgentTool`、`tool_definition`。** 哪些方法是必需、默认或 async？为什么参数边界是 `serde_json::Value`？
5. **`tack-agent-core/src/event.rs` —— `AgentEvent`。** 哪些事件是终止事件？每个事件由哪类 consumer 使用？
6. **`tack-agent-core/tests/loop_tests.rs` —— `ScriptedProvider`、`MockTool`、`multi_turn_tool_use`。** trait 实现怎样替换真实服务？
7. **`tack-session/src/context.rs` —— `build_session_path`。** 谁拥有 map、path 和返回 entry？环检测怎样工作？
8. **`tack-agent-core/src/agent_loop.rs` —— 先看 `agent_loop`，再看 `run_loop`。** 借助测试追踪一次工具调用，而不是通读每个 helper。
9. **`tack-app/src/print_mode.rs` —— `run_print`。** provider、工具、agent event 和 session 怎样组装起来？
10. **`tack-app/src/main.rs` —— `main` 和 `async_main`。** Tokio 在哪里构建，CLI 模式在哪里分发？

需要更深背景时，转读 [onboarding.zh-CN.md](onboarding.zh-CN.md) 和 [architecture.zh-CN.md](architecture.zh-CN.md)。修改会话前，还要阅读 [session-v4-protocol.zh-CN.md](session-v4-protocol.zh-CN.md)。

---

## 17. 四周练习计划与自测

可根据可用时间调整，不要因为“过了一周”就机械进入下一阶段。

### 第 1 周：Rust 基础与聚焦测试

- 完成第 1～4 章和独立练习。
- 阅读 `format_size`、`count_lines`、`StopReason`、`Message`、`AgentEvent::tag`。
- 添加并运行 `count_lines_learning_cases`。
- 自测：能解释表达式返回、`String` 与 `&str` 的区别，以及 `match` 为什么必须穷尽。

### 第 2 周：所有权、错误与迭代器

- 完成第 5～7 章。
- 在纸上推导 `build_session_path` 的类型。
- 阅读 `detect_image_mime_type` 和一条 `SessionError` 传播路径。
- 自测：通过借用修复 moved-value 示例，并说明一个确实需要 clone 的场景。

### 第 3 周：Trait、模块、Serde 与 async

- 完成第 8～11 章。
- 完成本地 `Summary` trait 小练习。
- 添加本地 `EventStream` channel 测试。
- 端到端阅读 `multi_turn_tool_use`。
- 自测：能解释 `Arc<dyn Provider>`、`impl Iterator`、mpsc 与 oneshot，以及 provider 错误为什么是带内事件。

### 第 4 周：完成并验证一个小贡献

- 完成第 12～15 章。
- 运行聚焦测试、package 测试、fmt 和 clippy。
- 可选：在本地实现但不注册 `TextStatsTool`。
- 只有修改在练习之外仍有价值时才提交 PR，并保持聚焦。
- 自测：不逐行背代码，也能讲清补丁中的所有权和错误流。

### 期末小测

1. 为什么 `format_size` 接收 `usize`，不写 `return` 也能返回不同格式的字符串？
2. 为什么只读参数通常用 `&str` 比 `String` 更好？
3. `.clone()` 与 `Arc::clone()` 在语义上有什么不同？
4. `?` 什么时候返回 `None`，什么时候返回 `Err`？
5. 为什么 `EventSender::end(self)` 能防止一类 bug？
6. `collect::<Option<Vec<_>>>()?` 表达了一系列可选转换的什么语义？
7. 为什么 `Vec<Arc<dyn AgentTool>>` 能容纳不同工具 struct？
8. 即使本机有凭据，为什么测试仍不得使用真实 provider？
9. 为什么修改 Serde 属性可能是兼容性变更？
10. 在完整 workspace 检查前，哪些命令可以证明一个小修改？

如果你能结合 Tack 示例回答这些问题，就可以开始通过小 issue 和聚焦 code review 继续学习，而不必一次读完整套代码。

---

## 附录 A：命令速查

```sh
# 环境
rustup show active-toolchain
rustc --version
cargo --version

# 聚焦开发循环
cargo check -p tack-tools
cargo test -p tack-tools --lib count_lines_learning_cases
cargo test -p tack-tools --lib
cargo clippy -p tack-tools --all-targets -- -D warnings
cargo fmt --all

# 导航 / 检查
rg -n "pub trait AgentTool" crates
cargo tree -p tack-agent-core
cargo test -p tack-agent-core --test loop_tests -- --list

# 不调用模型运行应用
cargo run -p tack-app -- --help
cargo build -p tack-app
cargo build --profile release-fast -p tack-app

# 完整 CI 风格检查
cargo test --locked --workspace
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

## 附录 B：部分练习答案

- **`AgentEvent::tag` 与 `&'static str`：**返回值全部是嵌入程序、在整个程序期间有效的字符串字面量。穷尽 match 意味着新增变体却不加分支会编译失败。
- **已移动的 `String`：**调用方仍拥有并需要原值时优先借用；需要两个独立拥有所有权的值时才 clone；一次性转换则优先消费。
- **`Arc::clone`：**克隆的是引用计数句柄，不是底层 `T`。对 `T` 调用 `value.clone()` 则遵循 `T` 自己的 `Clone` 实现。
- **迭代器 collect：**把 `Iterator<Item = Option<T>>` 收集为 `Option<Vec<T>>` 时，只有全部为 `Some` 才得到包含全部值的 `Some`；遇到 `None` 结果就是 `None`。在返回 `Option` 的上下文中，`?` 继续传播这个缺失。
- **Provider mock：**确定性的编排响应让事件顺序和错误行为可复现，使 CI 不依赖凭据、网络可靠性和不断变化的远程模型。

## 附录 C：Rust 官方资料

把这些资料作为项目学习时的参考书，不必全部读完才允许接触 Tack：

- [The Rust Programming Language（Rust Book）](https://doc.rust-lang.org/book/)
- [Rust By Example](https://doc.rust-lang.org/rust-by-example/)
- [The Cargo Book](https://doc.rust-lang.org/cargo/)
- [The Rust Reference](https://doc.rust-lang.org/reference/) —— 精确，但不是最友好的第一份教程
- [The async Book](https://rust-lang.github.io/async-book/)
- [Tokio 教程](https://tokio.rs/tokio/tutorial)
- [Serde 文档](https://serde.rs/)
- [Rust 编译器错误索引](https://doc.rust-lang.org/error_codes/error-index.html)

当 Rust Book 与大型项目之间显得脱节时，就回到 Tack 的一个小函数和一个小测试。这个反馈循环正是本教程的核心。

完成练习后，继续阅读[《用 Tack 进阶 Rust》](rust-intermediate-guide.zh-CN.md)，学习契约、装饰器、取消、迁移、属性测试和有测量的修改。
