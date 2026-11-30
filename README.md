# wasm-shell

以 **Bash 语法为前端、Wasm 组件为执行单元**的跨平台 Shell。同一批模块脱离开 Shell 后，仍是 Agent 可调用的系统交互能力。

**现状：里程碑 1 完成，里程碑 2 进行中。** 已有 `cat`、`echo`、`ls`、`grep` 四个 MoonBit 模块；宿主用 Rable 解析简单命令与管道、按注册表调度，契约 v0.2 用字节流传递 stdin/stdout。`cat`、`ls`、`grep` 通过 WASI preopen 访问真实文件：默认只读 cwd，可用 `--root`、`--allow-dir`/`--write` 配置多挂载与读写权限；重定向（`>`、`>>`、`<`、`2>`、`2>&1`）由宿主执行并受同一套沙箱约束。变量展开支持 `$VAR`、`${VAR}`、`${#VAR}`、`$?` 与赋值，环境变量需用 `--env` 显式放行；命令替换、REPL 尚未支持。计划见 [路线图](docs/09-roadmap.md)。

## release 构建

```bash
cargo build --release -p shell-cli
./target/release/shell-cli --version
./target/release/shell-cli -c "echo hi"
```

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

命令行模式（里程碑 2：解析 → 注册表 → 调度）：

```bash
cargo run -q -p shell-cli -- -l                   # 已注册命令
cargo run -q -p shell-cli -- -c "echo hello world"
cargo run -q -p shell-cli -- -c "echo hello | cat"
cargo run -q -p shell-cli -- -c "cat README.md"      # 真实文件，经 WASI preopen
cargo run -q -p shell-cli -- -c "cat ../outside.txt" # permission denied，退出码 1
cargo run -q -p shell-cli -- -c "ls"                 # 列目录（默认隐藏点文件）
cargo run -q -p shell-cli -- -c "ls -a"
cargo run -q -p shell-cli -- --root modules -c "ls"  # 换一个只读根
cargo run -q -p shell-cli -- -c "grep -n wasm README.md"
cargo run -q -p shell-cli -- -c "echo hello | grep -i HELLO"
cargo run -q -p shell-cli -- --write -c "echo hi > out.txt"    # 写 cwd 需要 --write
cargo run -q -p shell-cli -- -c "cat < README.md"
cargo run -q -p shell-cli -- --allow-dir D:\data=/data -c "ls /data"
cargo run -q -p shell-cli -- --env HOME -c 'echo "$HOME/x"'
cargo run -q -p shell-cli -- -c 'FOO=bar
echo $FOO'
cargo run -q -p shell-cli -- examples/scripts/control.sh
cargo run -q -p shell-cli -- examples/scripts/control.sh alpha beta
cargo run -q -p shell-cli -- -i
```

支持简单命令、`|` 管道、`;`/`&&`/`||` 列表、`if`/`for`/`while`/`until` 控制流、`test`/`[`/`true`/`false` 内置、命令替换 `$(...)`/反引号、未加引号展开的 field splitting、重定向、`$VAR`/`${VAR}`/`${#VAR}`/`$?`、`FOO=bar` 赋值与 `*`/`?`/`[...]` glob；文件访问默认只读 cwd，多挂载用 `--allow-dir`，写权限用 `--write` 或 `:rw` 显式开启。函数、`case`、`break`/`continue`、后台 `&`、`|&` 仍返回 `not supported yet`；field splitting 只区分“整词有引号/无引号”，未做逐段 IFS。`ls` 支持 `-a`/`-A`/`-1`，始终一行一个（不做 TTY 列布局）；`grep` 支持 `-i/-v/-n/-c/-l/-q/-h/-F/-E/-e`，正则方言是 MoonBit 的 Perl 风格引擎（不是 POSIX BRE/ERE）。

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
├── modules/{cat,echo,ls,grep}/ # 独立 MoonBit 组件项目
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
| 漏洞怎么报 | [SECURITY.md](SECURITY.md) |

## 关键设计

- **三层**：语法前端（Rust，非 Wasm）→ 宿主编排（调度、状态、平台、权限）→ 能力模块（Wasm 组件）。
- **双契约同源**：一个组件导出 Shell 命令接口与 Agent 工具接口，共享实现；权限裁决只在宿主，两套授权结论不混用。
- **降级而非假装**：没有 TTY/信号，`fg`/`bg`/`coproc` 明确报错；`&`/`wait`/`jobs` 用 TaskScope 合成任务表达。

## 与初始蓝图的差异

实测中最容易踩的几处：WIT 的 `record` 必须在 `interface` 内；Wasmtime 用 51 而非 22（`instantiate` 签名与错误类型都变了）；MoonBit 组件化还需 `wasm-tools component embed --encoding utf16` + `component new`。完整对照见 [模块开发指南 · 初始化实测修正](docs/08-module-guide.md#初始化实测修正)。

## 下一步

1. 命令替换与 field splitting；
2. REPL、脚本位置参数与 `cd`；
3. Windows 平台层、CI 与发布。

## License

[MIT](LICENSE) © 2026 morning-start