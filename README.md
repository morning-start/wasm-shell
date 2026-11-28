# wasm-shell

以 **Bash 语法为前端、Wasm 组件为执行单元**的跨平台 Shell。同一批模块脱离开 Shell 后，仍是 Agent 可调用的系统交互能力。

**现状：里程碑 1（骨架）已完成。** MoonBit 写的 `cat` 组件经 WIT 绑定被 Wasmtime 宿主加载调用；Bash 解析、调度、Agent 契约、作业控制尚未开始。计划见 [路线图](docs/09-roadmap.md)。

## 快速开始

前置：Rust、[MoonBit](https://www.moonbitlang.com/download/)、`wit-bindgen-cli`、`wasm-tools`。

```bash
cargo install wasm-tools
cargo install wit-bindgen-cli
```

构建 `cat` 模块并运行（Windows 用 PowerShell 5.1）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-module.ps1 cat
cargo run -q -p shell-cli -- modules/cat/cat.component.wasm hello.txt
# cat (wasm) received 2 args
```

```bash
./scripts/build-module.sh cat
cargo run -q -p shell-cli -- modules/cat/cat.component.wasm hello.txt
```

测试（组件未构建时自动跳过）：

```bash
cargo test -p shell-core
```

## 仓库结构

```text
wasm-shell/
├── Cargo.toml                  # virtual workspace（resolver = "2"）
├── wit/shell.wit               # 唯一契约真源
├── crates/
│   ├── shell-core/             # bindgen、组件加载与调用
│   └── shell-cli/              # 薄二进制
├── modules/cat/                # 独立 MoonBit 组件项目
├── scripts/                    # 生成绑定 → 构建 → 组件化
└── docs/                       # 需求、契约、安全、路线图、ADR
```

## 文档

完整索引与阅读路径见 [docs/README.md](docs/README.md)。

| 想了解 | 看这里 |
| --- | --- |
| 项目做什么、不做什么 | [定位与边界](docs/01-vision.md) |
| 三层结构与双契约 | [架构](docs/02-architecture.md) |
| 模块与宿主的约定 | [Shell 契约](docs/03-contract-shell.md) |
| Bash 兼容到什么程度、哪些明确不支持 | [兼容性与降级](docs/05-compatibility.md) |
| 权限模型与威胁 | [安全模型](docs/06-security.md) |
| 怎么写一个模块 | [模块开发指南](docs/08-module-guide.md) |
| 阶段目标与验收 | [路线图](docs/09-roadmap.md) |
| 选型为什么这样定 | [ADR](docs/adr/) |

## 关键设计

- **三层**：语法前端（Rust，非 Wasm）→ 宿主编排（调度、状态、平台、权限）→ 能力模块（Wasm 组件）。
- **双契约同源**：一个组件导出 Shell 命令接口与 Agent 工具接口，共享实现；权限裁决只在宿主，两套授权结论不混用。
- **降级而非假装**：没有 TTY/信号，`fg`/`bg`/`coproc` 明确报错；`&`/`wait`/`jobs` 用 TaskScope 合成任务表达。

## 与初始蓝图的差异

实测中最容易踩的几处：WIT 的 `record` 必须在 `interface` 内；Wasmtime 用 51 而非 22（`instantiate` 签名与错误类型都变了）；MoonBit 组件化还需 `wasm-tools component embed --encoding utf16` + `component new`。完整对照见 [模块开发指南 · 初始化实测修正](docs/08-module-guide.md#初始化实测修正)。

## 下一步

1. 接入 Rable 0.2.x，解析 `cat file.txt` 并调度到组件；
2. 加模块注册表与 `echo`/`ls`/`grep`；
3. 补 stdin/cwd/env 契约，让管道真正可用。
