# wasm-shell

一个"Rust 宿主 + WIT 契约 + MoonBit 能力模块"的最小可运行骨架。

当前状态：**里程碑 1 已跑通** —— MoonBit 编译出的 `cat` 组件，经 WIT 绑定、
被 Wasmtime 宿主加载并调用，参数与结构体返回值都能跨组件边界传递。

```text
$ cargo run -q -p shell-cli -- modules/cat/cat.component.wasm hello.txt
cat (wasm) received 2 args
```

## 目录结构

```text
wasm-shell/
├── Cargo.toml                  # virtual workspace（resolver = "2"）
├── wit/
│   └── shell.wit               # 唯一真源：宿主与模块共用的契约
├── crates/
│   ├── shell-core/             # WIT bindgen、组件加载、调用
│   └── shell-cli/              # 薄二进制：创建 Engine、跑一个模块
├── modules/
│   └── cat/                    # 独立 MoonBit 项目（不加入 Cargo workspace）
│       ├── moon.mod
│       ├── gen/                # wit-bindgen 生成（勿手改 top.mbt）
│       ├── world/              # 生成的世界绑定（当前无 import）
│       └── ...
└── scripts/
    ├── build-module.ps1        # 生成绑定 → moon build → 组件化
    └── build-module.sh
```

## 快速开始

前置：Rust（1.99 实测）、[MoonBit](https://www.moonbitlang.com/download/)、
`wit-bindgen-cli`、`wasm-tools`。

```bash
cargo install wasm-tools
cargo install wit-bindgen-cli
```

构建 `cat` 模块并运行：

```powershell
# Windows PowerShell 5.1
powershell -ExecutionPolicy Bypass -File scripts/build-module.ps1 cat
cargo run -q -p shell-cli -- modules/cat/cat.component.wasm hello.txt
```

```bash
# Git Bash / WSL / Linux / macOS
./scripts/build-module.sh cat
cargo run -q -p shell-cli -- modules/cat/cat.component.wasm hello.txt
```

脚本做四件事：把根 `wit/` 复制到模块目录 → `wit-bindgen moonbit` 生成绑定 →
`moon build --target wasm --release` → `wasm-tools component embed --encoding utf16`
+ `component new`。最后打印组件导出的接口。

端到端测试（组件未构建时自动跳过）：

```bash
cargo test -p shell-core
```

## 契约

`wit/shell.wit`：

```wit
package local:shell@0.1.0;

interface command {
    record command-output {
        stdout: string,
        stderr: string,
        exit-code: u32,
    }
    exec: func(args: list<string>) -> result<command-output, string>;
}

world shell-module {
    export command;
}
```

- `exec` 的 `args` 是完整 argv，`argv[0]` 是程序名；宿主按组件文件名
  （`cat.component.wasm` → `cat`）自动补上，调用方只传参数。
- 模块只导出、不导入：当前世界的组件没有 import，所以宿主用空 `Linker`
  就能实例化，暂时不需要 `wasmtime-wasi`。
- WIT 只有一个真源。`modules/*/wit/` 是构建脚本从根目录复制出来的输入，
  已加入 `.gitignore`，避免版本漂移。

## 与原方案的差异（实测修正）

原蓝图可以照着开始，但有几处直接照抄会失败，已在实现中修正：

| 原方案 | 实际做法 | 原因 |
| --- | --- | --- |
| `record command-output` 写在 `interface` 外面 | 放进 `interface command` 内 | WIT 不允许 package 顶层定义 `record`；类型必须属于某个 interface/world |
| wasmtime 22 | wasmtime 51.0.0 | 22 是 2024 年的版本；51 是 2026-11 的当前稳定版，组件 API 已变化 |
| 蓝图按旧版 API 写 `let bindings = ShellModule::instantiate(...)`，22 实际返回 `(bindings, instance)` | 51 的 `instantiate` 直接返回 `ShellModule` | 版本间 API 不同；以编译期签名 `(store, component, linker) -> Result<ShellModule>` 为准 |
| 用 `anyhow::Context` 包 `wasmtime` 错误 | `map_err(\|e\| anyhow!("...: {e}"))` | 51 的 `wasmtime::Error` 不实现 `std::error::Error`，不满足 `anyhow` 的 trait 约束 |
| 调 `ShellModule::add_to_linker(...)` | 不需要调用 | 世界没有 import，bindgen 不生成有意义的 linker 绑定；空 `Linker` 即可实例化 |
| `wit-bindgen moonbit` 之后 `moon build` 直接得到组件 | 还要 `wasm-tools component embed --encoding utf16` + `component new` | `moon build --target wasm` 产出核心模块；MoonBit 字符串是 UTF-16，embed 时必须指定编码 |
| 产物在 `modules/cat/target/wasm32-wasip2/release/cat.wasm` | `modules/cat/_build/wasm/release/build/gen/gen.wasm` → `cat.component.wasm` | MoonBit 不产出 wasm32-wasip2 目标；产物路径由 `moon` 的 `_build` 布局决定 |
| `rable = "0.1"` | 未接入；registry 当前为 0.2.2 | 里程碑 2 再做，避免在骨架阶段引入解析器复杂度 |
| `wasmtime-wasi` 依赖 | 暂不需要 | 组件无 import；等模块要读文件/环境变量时再加 |

补充：`moon build` 默认产 debug 构建（`_build/wasm/debug/`），脚本用
`--release`。组件体积实测 10,476 字节。

## 已验证

- `cargo build -p shell-cli` 通过；`cargo test -p shell-core` 1 passed。
- `wasm-tools component wit modules/cat/cat.component.wasm` 输出
  `world root { export local:shell/command@0.1.0; }`。
- 宿主传入 `["cat", "hello.txt"]`，模块返回
  `stdout = "cat (wasm) received 2 args\n"`、`exit-code = 0`。

## 下一步

1. **里程碑 2**：在 `shell-core` 接入 `rable`（0.2.x）做词法/语法解析，
   增加模块注册表（命令名 → 组件路径），把 `ShellState` 扩成 cwd/env/stdin，
   跑通 `cat file.txt` 的解析与调度。
2. **里程碑 3**：加第二个模块（`echo`），验证注册与调度的可扩展性；
   在 CI 里补上 `wasm-tools compose` 占位步骤。
3. 管道、重定向、作业控制仍然不进 WIT —— 等单命令链路稳定后再叠加。

## 开发约定

- 不要手改 `gen/` 下生成的 `top.mbt`；实现写在同包的 `impl.mbt` 里，
  重新生成绑定不会覆盖它。
- 改 `wit/shell.wit` 之后必须重跑构建脚本；宿主编译期绑定会立刻报错，
  这正是单一真源想要的效果。