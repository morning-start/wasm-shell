# 文档地图

> 状态：生效 v0.2 · 最后更新：2026-12-02 · 维护者：项目负责人
>
> 冲突处理原则：**行为以代码为准，契约以 wit/ 为准**。文档与二者不一致时，先改文档；若确属设计变更，补一篇 ADR，不改写历史文档。

## 这套文档回答什么

它把需求基线拆成可执行、可验收、可分工的几层：

| 层 | 要回答的问题 | 落在哪 |
| --- | --- | --- |
| 定位 | 做什么、不做什么、能力边界在哪 | 01 |
| 结构 | 三层怎么分、双契约怎么同源、状态放哪 | 02 |
| 契约 | 模块与宿主之间到底约定什么 | 03、04 |
| 行为 | Bash 兼容到什么程度、降级怎么说 | 05 |
| 信任 | 谁能授权、模块能碰什么 | 06 |
| 平台 | Windows 差异由谁吸收 | 07 |
| 工程 | 怎么加一个模块、怎么验收 | 08 |
| 节奏 | 每个阶段交付什么、什么时候算完成 | 09 |
| 决策 | 为什么是现在这个方案 | adr/ |

## 阅读路径

- **第一次接触项目**：01 → 02 → 03
- **要写一个模块**：08 → 03（契约）→ 05（降级语义）
- **做安全审查 / 接 Agent**：06 → 04
- **排期、验收、对外沟通**：09 → 02
- **想知道某个选型为什么这样定**：adr/

## 文档清单

| 编号 | 文件 | 内容 | 状态 | 对应阶段 |
| --- | --- | --- | --- | --- |
| — | [01-vision.md](01-vision.md) | 定位、目标/非目标、能力边界、成功标准 | 草案 v0.1 | 全程 |
| — | [02-architecture.md](02-architecture.md) | 三层结构、双契约同源、宿主内部模块、数据流 | 草案 v0.1 | 全程 |
| — | [03-contract-shell.md](03-contract-shell.md) | Shell 命令 WIT 契约、语义、版本与扩展路线 | 草案 v0.1 | 一 |
| — | [04-contract-agent.md](04-contract-agent.md) | Agent 工具契约、capabilities.json、OCI 发布 | 草案 v0.1 | 二 |
| — | [05-compatibility.md](05-compatibility.md) | Bash 支持矩阵、作业控制降级、错误码与文案 | 草案 v0.1 | 一/三 |
| — | [06-security.md](06-security.md) | 信任边界、权限裁决、威胁与缓解、审查责任 | 草案 v0.1 | 全程 |
| — | [07-platform-windows.md](07-platform-windows.md) | 平台抽象层、路径与终端差异 | 草案 v0.1 | 一 |
| — | [08-module-guide.md](08-module-guide.md) | 模块开发、构建、测试、发布、常见坑 | 草案 v0.1 | 一/二 |
| — | [09-roadmap.md](09-roadmap.md) | 阶段目标、验收标准、风险与成本假设 | 草案 v0.1 | 全程 |
| ADR-0001 | [adr/0001-wit-single-source.md](adr/0001-wit-single-source.md) | WIT 放根目录、生成绑定，不各 crate 一份 | 生效 | — |
| ADR-0002 | [adr/0002-wasmtime-51.md](adr/0002-wasmtime-51.md) | 宿主运行时固定 Wasmtime 51，不用 22 | 生效 | — |
| ADR-0003 | [adr/0003-bash-parser-rable.md](adr/0003-bash-parser-rable.md) | Bash 解析不自己写，首选 Rable | 生效 | — |
| ADR-0004 | [adr/0004-dual-contract.md](adr/0004-dual-contract.md) | 双契约同源模块，权限裁决留在宿主 | 草案 | 二 |
| ADR-0005 | [adr/0005-wasi-02-baseline.md](adr/0005-wasi-02-baseline.md) | WASI 0.2 为基线，0.3 不绑 | 生效 | — |
| ADR-0006 | [adr/0006-task-scope.md](adr/0006-task-scope.md) | 作业控制用 TaskScope 合成进程 | 草案 | 三 |
| ADR-0007 | [adr/0007-windows-platform-layer.md](adr/0007-windows-platform-layer.md) | Windows 差异由宿主平台层吸收 | 草案 | 一 |
| ADR-0050 | [adr/0050-mixed-sink.md](adr/0050-mixed-sink.md) | 混合管道最后一级原生命令直通终端 | 生效 | 三 |
| ADR-0051 | [adr/0051-pipeline-stdin.md](adr/0051-pipeline-stdin.md) | 管道 stdin 由后台线程写入，避免大输入死锁 | 生效 | 三 |
| ADR-0052 | [adr/0052-ps1.md](adr/0052-ps1.md) | REPL 提示符读 `PS1`/`PS2` 并展开转义 | 生效 | 一 |
| ADR-0053 | [adr/0053-dynamic-vars.md](adr/0053-dynamic-vars.md) | `RANDOM`/`SECONDS` 每条命令刷新 | 生效 | 一 |
| ADR-0054 | [adr/0054-sandbox-denial.md](adr/0054-sandbox-denial.md) | 沙箱模式对外部命令返回 126，不静默回退原生 | 生效 | 一 |

## 文档约定

- **状态**：`草案`（可讨论、可改）→ `评审中`（冻结结构，只改细节）→ `生效`（实现须遵守）→ `已废弃`（保留链接，指向替代文档）。
- **单一真源**：WIT 只看仓库根 `wit/`；命令与产物路径只看 `scripts/`；文档里的代码片段是解释，不是可复制粘贴的实现。
- **决策记录**：改变已生效的决策，新增 ADR 并把旧 ADR 标记 `Superseded by ADR-XXXX`，不删旧文。
- **数字**：兼容性用例数、体积、成本都是"截至某时"的估算，注明来源与日期；未经复核的数字标 `待复核`。
- **语言**：文档中文，标识符、命令、契约英文。

## 术语表

| 术语 | 含义 |
| --- | --- |
| 语法前端 | 把 Bash 源码解析成 AST 的 Rust 部分，不含执行 |
| 宿主 | 运行 Wasm、解释 AST、调度模块、做权限裁决的 Rust 程序 |
| 能力模块 | 以 Wasm 组件形式实现、导出 WIT 接口的功能单元，如 `cat` |
| 双契约 | 同一模块同时导出 Shell 命令接口与 Agent 工具接口 |
| 合成进程 / TaskScope | 不依赖 OS 进程、由宿主调度的任务树，用于受限的 `&`/`wait`/`jobs` |
| 能力清单 | `capabilities.json`，模块声明所需权限的 sidecar 文件 |
| 降级语义 | 无法等价支持 Bash 特性时，明确报错而不是静默改行为 |

## 当前实现状态

- 里程碑 1 完成：WIT → MoonBit 绑定 → Wasm 组件 → Wasmtime 加载调用，`cat` 端到端跑通。
- 里程碑 2 进行中：契约 v0.2（stdin + 字节输出）、`cat`/`echo`/`ls`/`grep` 模块、WASI 多挂载 preopen、重定向与写权限、变量/命令替换与展开操作符、控制流、函数与 `local`、数组、算术、`[[ ]]`、`trap`、作业控制（`&`/`jobs`/`wait`/`kill`/`disown`）、原生 PATH 执行与流式管道、REPL（历史/补全/续行/`PS1`）、Windows 长路径与 Job Object；截至 2026-12-02，129 个 shell-core 测试与 6 个 CLI 测试通过。
- 尚未支持：完整 IFS field splitting、关联数组、真实信号投递、`fg`/`bg`/`coproc`、进程替换、Agent 契约与 OCI 安装——遇到时明确报错（见 [05](05-compatibility.md)）。
- 现状细节以 [../README.md](../README.md) 与 [09-roadmap.md](09-roadmap.md) 为准。