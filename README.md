# wasm-shell

**Windows 上可直接运行的 Bash 兼容 Shell**：Bash 语法前端 + 原生 PATH 命令 + 可选 wasm 模块。wasm 模块同时可作为 Agent 的安全能力层。

**现状：main 从 v0.1.0 重新起步，优先做 Windows Bash。** 已有 Bash 语法前端、控制流、函数、重定向、here-doc、变量/命令替换、REPL，以及 `cat`/`echo`/`ls`/`grep` 四个 MoonBit 模块。main 已加入原生 PATH fallback：普通模式可跑 `cmd`、`.exe`、`.cmd`/`.bat`，`--sandbox` 只允许内建 + wasm（外部命令返回 126 `permission denied: native execution is disabled`，不会静默回退）。展开后全为原生命令的管道已改为进程间流式连接（变量/引号可用）；CLI 对单条/整条原生 pipeline 及混合 pipeline 的最后一级直接继承终端输出，单个 `>`/`>>`/`2>`、`> f 2>&1` 及 `< in`/`< in > out`/`&>` 直接接文件；含 glob/重定向/内建/wasm 的管道仍是缓冲式。已支持 `RANDOM`/`SECONDS`、`PS1`/`PS2` 提示符、`pwd -P`、`shopt -s nullglob`/`dotglob`/`failglob`/`-q`、`cd`/`cd ~`/`cd -`/`PWD`/`OLDPWD`、`set -o` 查询、算术 `$((...))` 与 `((...))`（含位运算）、基础 `[[ ]]`（含 `-v`）、`source`/`.`（带位置参数）、`shift`和 `read`/`read -p`/`read -n`；交互式 REPL 已支持行编辑、历史、首词命令补全、参数路径补全、变量名补全和 Ctrl-C/Ctrl-D；已内建 `printf`/`printf -v`、`type`；已支持函数 `local` 作用域、`unset`/`unset -f`、基础索引数组、数组切片、标量 `${x:off:len}`、`${x^^}`/`${x,,}`、`${x:-default}`、`${x#pre}`/`${x%suf}`（支持 `*`/`?`/`[a-z]`）、`${x/pat/repl}`（支持 glob）、`trap ... EXIT`/`INT`/`ERR`、`trap -p`；Ctrl-C 可中断前台原生命令；原生命令支持 `.exe/.cmd/.bat/.ps1`、长路径、`&`、`jobs`/`jobs -p`、`wait`/`wait -n`、`kill %job`、`disown`，参数/路径补全、完整 Bash 兼容尚未完成；路线见 [路线图](docs/09-roadmap.md) 与 [ADR 0008](docs/adr/0008-native-execution.md)。

## release 构建

```bash
cargo build --release -p shell-cli
./target/release/shell-cli --version
./target/release/shell-cli -c "echo hi"
./target/release/shell-cli -c "cmd /C echo native"
./target/release/shell-cli --sandbox -c "cmd /C echo denied"
# wasm-shell: cmd: permission denied: native execution is disabled  (退出码 126)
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

支持简单命令、`|` 管道、`;`/`&&`/`||` 列表、`if`/`for`/`while`/`until` 控制流、`test`/`[`/`true`/`false` 内置、命令替换 `$(...)`/反引号、未加引号展开的 field splitting、重定向、`$VAR`/`${VAR}`/`${#VAR}`/`$?`、`FOO=bar` 赋值与 `*`/`?`/`[...]` glob；文件访问默认只读 cwd，多挂载用 `--allow-dir`，写权限用 `--write` 或 `:rw` 显式开启。函数、`case`、`break`/`continue`、后台 `&` 与 `jobs`/`wait`/`disown`、`|`/`|&` 均可用；field splitting 只按空白切分，**不识别自定义 `IFS`**（`IFS=:` 后 `$y` 不会按冒号拆开）。`ls` 支持 `-a`/`-A`/`-1`，始终一行一个（不做 TTY 列布局）；`grep` 支持 `-i/-v/-n/-c/-l/-q/-h/-F/-E/-e`，正则方言是 MoonBit 的 Perl 风格引擎（不是 POSIX BRE/ERE）。

测试前必须先构建能力模块——`echo`、`cat`、`ls`、`grep` 都是 wasm 模块而非常规内建，没有它们连管道都跑不起来：

```powershell
./scripts/build-all.ps1          # Windows
```

```bash
./scripts/build-all.sh           # Linux/macOS
```

然后：

```bash
cargo test -p shell-core
cargo test -p shell-cli
```

没有构建模块时，内建命令仍可用（registry 允许模块目录缺失），但依赖 wasm 阶段的测试会失败——这是有意的，静默跳过会让 CI 假绿。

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
## 安全边界

- 内建命令在宿主进程内执行；
- wasm 模块受沙箱、capabilities、fuel/内存/墙钟限制；
- 原生命令（`.exe/.cmd/.bat/.ps1`）**不在 wasm 沙箱内**，普通模式等同用户 Shell；
- 不可信脚本或 Agent 调用请使用 `--sandbox`，它只允许内建 + wasm；
- Agent 侧入口：`shell-cli --agent-list` / `--agent-call <tool> -` / `install <src> --digest sha256:…` / `--mcp`（stdio JSON-RPC，`WASM_SHELL_MCP_ALLOW` 显式批准工具）；
- Windows 使用 Job Object 的 kill-on-close、512 MiB 进程内存、1 GiB Job 内存、64 进程上限、50% CPU 硬上限（库 API 可重配）；仍没有受限令牌，不能当作安全沙箱。