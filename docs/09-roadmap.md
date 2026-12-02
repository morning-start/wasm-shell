# 路线图

> 状态：草案 v0.3 · 最后更新：2026-12-03
>
> 时间与成本是规划假设，不是承诺；每个阶段结束设一个"继续/调整"的决策点。

## 阶段总览

| 阶段 | 主题 | 时长（估） | 退出标准 |
| --- | --- | --- | --- |
| 一 | Shell 骨架 + 基础模块 | 4–6 个月 | 常用脚本能跑；4 个基础模块；Windows/Linux 一致（除已声明差异） |
| 二 | Agent 接口 + OCI | 3–4 个月 | 同一模块 Shell/Agent 双用；OCI 拉取带 digest 校验；拒绝路径可读 |
| 三 | 受限作业控制 + 扩展 | 3–4 个月 | `&`/`wait`/`jobs` 有定义明确、可测试的 TaskScope 语义 |

合计 10–14 个月，1.5–2 人核心团队。粗估人力成本 ¥40–60 万；外包+兼职原型可压到 ¥15–25 万（需求基线数字，待复核）。基础设施：Wasmtime/Rable/OCI 免费层零成本，规模化后 OCI 托管约 ¥3,000–5,000/年。

## 阶段一

### 已完成：里程碑 1（骨架）

- [x] Cargo workspace：`shell-core` + `shell-cli`
- [x] 根 `wit/shell.wit` 单一真源
- [x] wasmtime `bindgen!` 编译期绑定
- [x] MoonBit `cat` 组件：WIT → 绑定 → wasm → 组件 → 调用
- [x] 端到端测试（`cargo test -p shell-core`，组件缺失时跳过）
- [x] 构建脚本（PowerShell + Bash）
- 证据：`cat (wasm) received 2 args`，组件 10,476 B

### 里程碑 2：最小闭环

目标：`cat file.txt` 从解析到执行全链路。**进行中。**

已完成（2026-11-30）：

- Rable 0.2.2 接入，`parse_line` 支持简单命令、管道、整词引号、换行分隔的多命令；
- 契约升到 v0.2：`exec(args, stdin)`，`stdout`/`stderr` 为 `list<u8>`（二进制安全）；
- 执行器支持管道：前段 stdout 作为后段 stdin，stderr 直通，退出码取最后一段；
- 注册表按 `modules/<name>/<name>.component.wasm` 发现，`-l` 可列出；
- `cat`、`echo` 两个模块，统一构建链（约 19 KB / 12 KB）；
- 宿主接入 `wasmtime-wasi`：每次调用一个只读 cwd preopen，WASI 0.2.12；
- `cat` 真正读文件（含二进制），绝对路径与 `..` 越界实测被拒；
- `ls` 落地：`-a`/`-A`/`-1`、多操作数、目录头、文件操作数、bash 风格排序；
- `grep` 落地：`-i/-v/-n/-c/-l/-q/-h/-F/-E/-e`，多文件前缀，stdin/文件；
- 多挂载 preopen 与 `--allow-dir`（只读/读写），模块侧按最长前缀解析 guest 路径；
- 重定向 `>`/`>>`/`<`/`2>`/`2>&1` 由宿主执行，写权限默认关闭、显式开启；
- 变量展开 `$VAR`/`${VAR}`/`${#VAR}`/`$?`、`FOO=bar` 赋值、`--env` 白名单；解析器保留原始 word，执行前展开；
- 列表 `;`/`&&`/`||` 按退出码门控；命令找不到也继续列表；后台 `&` 仍拒绝；
- glob `*`/`?`/`[...]` 由宿主在 argv 上展开（隐藏文件、无匹配、引号规则按 bash 子集）；
- `if/elif/else`、`for ... in`、`while/until`、`test`/`[` 内置，`shell-cli script.sh` 脚本入口；
- 命令替换 `$(...)`/反引号：递归执行、去尾随换行、嵌套上限；
- field splitting 子集：无引号整词按空白拆分，有引号保持一个字段；展开后的 glob 继续匹配；
- 重定向按 fd 目标顺序解析（`2>&1 > f` 与 `> f 2>&1` 区分），同文件共享句柄；
- `Session` 持久化（REPL）、脚本位置参数 `$0`/`$1`…、`exit`；
- `/dev/null` 跨平台映射；GitHub Actions Windows/Linux 矩阵（fmt、test、release build）；
- REPL 多行续行（关键字/管道/`&&` 未闭合时继续读入）；
- 与 bash 的差分测试骨架（bash 不存在时自动 skip）；
- `$#`、`$@`/`$*`（空格拼接）支持；
- 逻辑 cwd：`pwd`/`cd`，`Sandbox::with_cwd` 派生每命令视图，模块/glob/重定向/`test` 跟随；ADR 0005；
- `break`/`continue`（单层）接入 `for`/`while`/`until`；
- `case ... esac`（`;;` + 通配模式）解析与执行；
- `set -e`/`set +e` 最小语义（条件/`&&`/`||` 豁免）；
- `set -u`/`set +u`（未绑定变量报错）；
- Windows 长路径：canonicalize 失败时回退到扩展长度前缀；
- `/tmp` 默认只读映射（CLI 层自动挂载，显式 `:rw` 可覆盖）；
- 函数定义/调用：位置参数绑定与恢复、递归上限、`return`；
- `set -o pipefail`：管道任一段非零提升为整体状态；
- here-doc：`<<`/`<<-`、引号定界符、变量/命令替换、Tab 剥离。
- `--root <dir>` 可配置只读根；
- 2026-12-02 现状：128 个 shell-core 测试 + 6 个 CLI 测试通过；新增 `[[ ]]`/数组/算术、`trap -p/-l`、`jobs -p/-l/-r/-s`、`wait -n`/`wait PID`、`kill`/`disown`、`printf -v`、`shopt nullglob/dotglob/failglob`、`printf %q`、`cd -`/`~`/`pwd -P`、`PS1`/`PS2`、`RANDOM`/`SECONDS`、原生重定向与混合管道末级流式；
- `shell-cli -c` 与 `-l` 两个入口；
- 2026-11-30 快照：93 个测试通过（18 单元 + 1 CLI 单元：11 解析 + 7 展开 + REPL 续行；5 cat + 9 调度 + 10 ls + 11 grep + 4 glob + 4 控制流 + 2 命令替换 + 2 field splitting + 4 挂载 + 6 重定向 + 2 沙箱 + 2 会话 + 1 差分 + 1 位置参数 + 1 cwd + 2 loop + 1 case + 1 errexit + 1 nounset + 1 longpath + 1 function + 1 return + 1 pipefail + 1 heredoc）。

| 工作项 | 状态 | 验收 |
| --- | --- | --- |
| 接入 Rable 0.2.x | ✅ 子集 | 简单命令/管道/引号跑通；重定向、列表、展开返回 `Unsupported` |
| 模块注册表 | ✅ | `-l` 列出 `cat`/`echo`；无硬编码路径 |
| stdin / 字节输出契约 | ✅ v0.2 | `echo hello \| cat` 与二进制透传通过 |
| `cat` / `echo` | ✅ | `cat` 读文件与 stdin；`echo` 纯函数 |
| `ShellState`：cwd/env | ✅ 部分 | cwd 由挂载体现；env 通过宿主展开与 export 传给原生子进程 |
| 文件系统能力（WASI preopen） | ✅ 只读 cwd | `cat` 读文件、绝对路径/`..` 拒绝；`ls` 待做 |
| `ls` | ✅ | `-a`/`-A`/`-1`、多操作数、文件操作数、越界拒绝 |
| `grep` | ✅ | `-i/-v/-n/-c/-l/-q/-F/-e`、多文件、stdin；正则方言见 05 |
| 多挂载 / 重定向 / 写权限 | ✅ | `--allow-dir`、`--write`、`>`/`>>`/`<`/`2>`/`2>&1` |
| 变量 / 赋值 / `$?` / env 白名单 | ✅ 子集 | 无 field splitting；`${...}` 操作符与命令替换未做 |
| REPL 与脚本文件执行 | ✅ | `-i`、`script.sh`、历史/补全/续行/PS1 |
| Windows 平台层第一版 | ✅ 子集 | 长路径/UNC 拒绝/CRLF/`.ps1`/Job Object 用例通过 |

**决策点 G1**：Rable 在 Windows 上的稳定性与用例通过率是否达标？不达标则评估 shrub-parser 切换（见 [ADR-0003](adr/0003-bash-parser-rable.md)）。

### 里程碑 3：脚本能力

控制流（`if`/`for`/`while`/`case`）、函数、`&&`/`||`、`set -e`/`-u`/`-o pipefail`、glob、here-doc；差分测试接入 CI。

## 阶段二

- Agent `tool` 世界与 `list`/`call` 草案定稿；
- `capabilities.json` + deny-by-default 裁决；
- OCI 发布/拉取（digest 固定，签名评估）；
- MCP 通道（与 ACT 对齐的评估）；
- Shell 侧 `install` 命令与模块更新策略；
- 负向安全测试（无权限下读文件/联网必须失败）。

**决策点 G2（已决）**：清单嵌入组件 custom section，**嵌入优先、sidecar 回退**；签名不进本阶段。
详见 [ADR-0062](adr/0062-capabilities-embedding.md)。

## 阶段三

- `TaskScope` 合成进程树：`&`、`wait`、`jobs`、受限 `kill` → **✅ 已实现（限原生命令）**：`jobs` 显示 `[1] Running`/`[1] Done`，`wait` 按 PID 或 `-n` 等待；**wasm 模块不能后台执行**（`background: echo: only native commands are supported`），因为模块调用是同步的，没有可挂起的执行上下文
- ~~流式 I/O（评估 WASI 0.3）~~ → **已决策：不绑 WASI 0.3**（[ADR-0061](adr/0061-wasm-streaming.md)）；原生段已真流式，wasm 段保持整块契约
- 模块库扩展与体积治理 → **已建基线**（[11](11-module-size.md)：grep 206 KB，其中 114 KB 是 regexp Unicode 表，已设预算守护）
- 性能基线 → **已建立并优化**（[10](10-performance.md)：wasm 每命令 32 ms → 1.9 ms，因组件解码被缓存）
- 从 sidecar 迁移到嵌入/签名模型的评估 → **嵌入已实现并优先**（[ADR-0062](adr/0062-capabilities-embedding.md)，代价 136 B）；签名后置

**决策点 G3（已决）**：WASI 0.3 是否已足够成熟，值得把流式 I/O 绑上去？
→ **否**。wasmtime 51 的 `wasmtime-wasi` 已有 `p3` feature（`component-model-async` + `component-model-bytes`），
但当前 `exec` 的整块语义对管道内 wasm 级是正确的，改契约需重写全部模块且收益 < 成本。
详见 [ADR-0061](adr/0061-wasm-streaming.md)。重新评估条件：出现「wasm 模块必须处理几十 MB 输入」的真实需求，或 `p3` 转为默认。

## 风险

| 风险 | 影响 | 应对 |
| --- | --- | --- |
| Rable 在 Windows 或复杂语法上不达标 | 阶段一延期 | 预留 shrub-parser 切换；先跑用例再承诺 |
| MoonBit 生态摩擦（失败率约 Rust 2.25 倍） | 模块交付慢 | 小模块先行；复杂模块用 Rust；不按 Rust 效率排期 |
| WASI 0.3 生态节奏 | 流式 I/O 延期 | 0.2 基线可用；流式作为增强而非前置 |
| OCI/Agent 生态未定型 | 阶段二返工 | 先固定 digest 与 sidecar，签名/嵌入后置 |
| 范围膨胀（想兼容全部 Bash） | 永远发不出去 | 以本文与 [05](05-compatibility.md) 的矩阵为准，差异写文档 |
| 安全审查责任被误解 | 用户误信"清单=安全" | [06](06-security.md) 明确声明 + 安装提示 |

## 排期建议

- 阶段一先做 **Windows 可用的最小闭环**，再做语法广度；否则容易在解析器细节里出不来。
- 每个里程碑先写验收用例，再写实现；没有用例的能力不进矩阵。
- 文档与 ADR 跟代码同一提交更新，避免"文档追代码"。