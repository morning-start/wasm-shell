# 模块开发指南

> 状态：草案 v0.1 · 适用阶段：一/二 · 最后更新：2026-11-28

## 选语言

| 模块类型 | 首选 | 理由 |
| --- | --- | --- |
| 轻量文本/路径处理（`cat`、`echo`、`basename`） | MoonBit | 产物小、调用开销低 |
| 复杂解析/正则/网络（`grep` 完整版、`curl`） | Rust | 生态成熟，失败率低于 MoonBit |

策略是"MoonBit 优先、Rust 补充"，但**不按 Rust 的迭代效率规划 MoonBit 交付**：MoonBit 生态年轻，编译失败率约为 Rust 的 2.25 倍（需求基线数字，待复核）。先用小模块验证开发体验，再扩大占比。

当前仓库只有 MoonBit 路径；Rust 模块脚手架在阶段二补。

## 目录与命名

```text
modules/<name>/
├── moon.mod                 # 模块声明，name 与目录同名
├── gen/                     # wit-bindgen 生成（勿手改 top.mbt）
│   └── interface/local/shell/command/
│       ├── top.mbt          # 类型 + 声明
│       └── impl.mbt         # 你的实现（不在生成范围）
├── world/                   # 世界绑定（当前无 import）
├── wit/                     # 构建时从根 wit/ 复制，gitignore
└── <name>.component.wasm    # 产物，gitignore
```

- 目录名 = 命令名，小写、无空格；避免与 Bash 内建冲突（`cd`、`export` 等由宿主实现，不做成模块）。
- 一个模块只做一件事；需要组合时由管道/调度完成，不在模块里内建别的命令。

## 需要 WASI 的模块

默认 world 是 `shell-module`（只导出 `command`）。要读文件时：

1. 在模块目录放 `world.txt`，内容为 `shell-guest`；
2. 根 `wit/` 的 `shell-guest` world 声明 `wasi:filesystem/types@0.2.12`、`preopens`、`io/streams`；`wit/deps/` 里放对应版本的 WASI WIT（当前从 wasmtime v51 取）；
3. 构建脚本会按 world 调 `wit-bindgen -w`，并把 `@preopens`/`@types`/`@utf8` 注入生成包的 `moon.pkg`；
4. 模块里用 `@preopens.get_directories()` 拿到 preopen，再用 `Descriptor::open_at`/`read`；路径相对 guest 的 `.`。

宿主每次调用只给**只读 cwd**；绝对路径和 `..` 越界会被拒绝，模块要把 `ErrorCode` 转成 stderr + 非零退出码，而不是 `Err(...)`。WASI 版本必须与 wasmtime-wasi 一致（0.2.12），换版本需要同时换 `wit/deps` 和宿主依赖。

### 第三方 MoonBit 依赖（以 `grep` 的 regexp 为例）

`moon add moonbitlang/regexp` 会写进 `moon.mod`；但 `wit-bindgen` 每次会重写 `moon.mod`，所以构建脚本在生成前备份、生成后还原。生成包的 `moon.pkg` 里还要注入 `"moonbitlang/regexp" @regexp`，脚本通过检查 `moon.mod` 是否含该依赖来决定。`.mooncakes/` 是下载缓存，已加入 `.gitignore`。

## 新建一个 MoonBit 模块

仓库里的 `echo` 就是按下面步骤建的，可以对照 [modules/echo](../modules/echo/) 看结果：

```bash
# 1. 从根 WIT 生成项目骨架（脚本会自动复制 wit/；手工做时先复制）
mkdir -p modules/echo
cp wit/*.wit modules/echo/          # 或先建 wit/ 目录
wit-bindgen moonbit wit/shell.wit --out-dir modules/echo \
  --project-name echo --derive-eq --derive-debug --derive-error

# 2. 在 gen/interface/local/shell/command/impl.mbt 写实现
#    （生成的 top.mbt 里是 `declare pub fn exec(...)`，不要手改）

# 3. 构建 + 组件化
powershell -ExecutionPolicy Bypass -File scripts/build-module.ps1 echo
# 或：./scripts/build-module.sh echo

# 4. 跑
cargo run -q -p shell-cli -- modules/echo/echo.component.wasm hello
```

`impl.mbt` 的形式：

```moonbit
///|
pub fn exec(args : Array[String]) -> Result[CommandOutput, String] {
  Ok({
    stdout: args.join(" ") + "\n",
    stderr: "",
    exit_code: 0,
  })
}
```

要点：

- `stdout`/`stderr`/`exit_code` 字段名由 WIT 决定；`exit_code` 是 WIT 的 `exit-code`。
- 正常失败（如文件不存在）用 `exit_code` + `stderr`；`Err(...)` 只用于"模块无法产出结果"。
- 返回的字符串是 UTF-8 语义；MoonBit 内部 UTF-16 由构建链转码，不要手动转换。

## 构建脚本做了什么

[`scripts/build-module.ps1`](../scripts/build-module.ps1) / [`.sh`](../scripts/build-module.sh)：

1. 把根 `wit/*.wit` 复制到模块 `wit/`（唯一真源在根）；
2. `wit-bindgen moonbit ... --project-name <name>` 生成/更新绑定；
3. `moon build --target wasm --release`；
4. `wasm-tools component embed wit _build/wasm/release/build/gen/gen.wasm --encoding utf16`；
5. `wasm-tools component new ... -o <name>.component.wasm`；
6. 打印 `wasm-tools component wit` 的接口，便于核对。

**不要跳过 embed 的 `--encoding utf16`**：MoonBit 字符串是 UTF-16，少了它，组件边界的字符串会乱码或直接类型不匹配。

## 测试

1. 先看接口：
   `wasm-tools component wit modules/<name>/<name>.component.wasm`
2. 单独跑：
   `cargo run -q -p shell-cli -- modules/<name>/<name>.component.wasm <args...>`
3. 加集成测试：参照 [`crates/shell-core/tests/cat_component.rs`](../crates/shell-core/tests/cat_component.rs)，断言 argv 与返回值；组件缺失时应跳过而不是失败。
4. 负向用例：非法参数、空 argv、超长输出，确认退出码与错误路径。

## 体积预算

| 模块 | 实测 | 预算 |
| --- | --- | --- |
| `cat`（含 WASI fs） | 19,407 B | < 50 KB |
| `echo` | 12,123 B | < 50 KB |
| `ls`（WASI 目录遍历） | 27,793 B | < 50 KB |
| `grep`（含 regexp 引擎） | 205,346 B | < 500 KB |
| 基础文本模块 | — | < 100 KB |
| 含正则/网络 | — | 单独评估 |

体积主要来自 MoonBit 运行时。多个模块共有的那部分不能共享（每个组件自带），所以"拆得很碎"会放大总体积；拆模块时同时看功能边界与体积。

## Rust 模块（阶段二补）

- 用 `wit-bindgen` 的 Rust guest 宏生成导出，目标 `wasm32-wasip2`；
- 仍需导出 `local:shell/command`，构建后同样用 `wasm-tools component wit` 验证；
- 适合正则、网络、复杂文本；不适合"只为省几十 KB"的场景。

## 初始化实测修正

以下是照着初始蓝图做会踩到的坑（已完成修正）：

| 蓝图 | 实际 | 原因 |
| --- | --- | --- |
| `record` 写在 `interface` 外 | 放进 `interface command` 内 | WIT 不允许 package 顶层定义 `record` |
| wasmtime 22 | wasmtime 51.0.0 | 旧版 API 与当前组件模型不一致，见 [ADR-0002](adr/0002-wasmtime-51.md) |
| `instantiate` 解构元组 | 直接得到 `ShellModule` | 51 的签名是 `(store, component, linker) -> Result<ShellModule>` |
| `anyhow::Context` 包 wasmtime 错误 | `map_err` 转成 `anyhow!` | `wasmtime::Error` 不实现 `std::error::Error` |
| 调 `add_to_linker` | 不调 | 世界没有 import，空 `Linker` 即可实例化 |
| `wit-bindgen` + `moon build` 即得组件 | 还要 embed + `component new` | `moon build` 只产出核心模块；字符串需 UTF-16 转码 |
| 产物在 `target/wasm32-wasip2/...` | `_build/wasm/release/build/gen/gen.wasm` | MoonBit 不走 wasm32-wasip2 目标 |
| `rable = "0.1"` | 未接入；registry 为 0.2.2 | 阶段二再做，见 [ADR-0003](adr/0003-bash-parser-rable.md) |
| 依赖 `wasmtime-wasi` | 暂不需要 | 组件无 import；需要文件/环境时再加 |
| `derive(Show)` | 用 `--derive-debug` | 新版 MoonBit 标记 `derive(Show)` 为 deprecated |
| `String::to_bytes` 输出乱码（UTF-16） | 产出字节用 `@utf8.encode(s).to_fixedarray()` | MoonBit 字符串是 UTF-16，`to_bytes` 得到的是 UTF-16 字节；组件边界的 `string` 才由 embed 转码 |
| 生成包缺少 `@utf8` import | 构建脚本在 `gen/interface/*/*/*/moon.pkg` 注入 | `wit-bindgen` 每次重写该文件，手工加的 import 会被覆盖 |

## 发布清单（阶段二）

- [ ] 组件通过 `wasm-tools component wit` 校验，接口与版本符合预期；
- [ ] 提供 `capabilities.json`，且实际行为不超过声明；
- [ ] 记录源码链接、构建命令、digest；
- [ ] 在无权限环境下跑过负向测试（读文件/联网必须失败）；
- [ ] 体积与启动时间记录在 README 或发布说明。