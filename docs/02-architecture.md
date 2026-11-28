# 架构

> 状态：草案 v0.1 · 适用阶段：全程 · 最后更新：2026-11-28

## 三层结构

```text
Bash 脚本
   │  (文本)
   ▼
┌──────────────────────────────┐
│ 宿主（Rust，原生二进制）      │
│  ├ 语法前端：Bash → AST      │
│  ├ 解释/执行器：AST → 调度   │
│  ├ 模块注册表：命令名 → 组件 │
│  ├ 能力裁决：授予/拒绝        │
│  └ Wasmtime：加载与调用组件   │
└──────────────┬───────────────┘
               │ WIT（组件模型）
               ▼
┌──────────────────────────────┐
│ 能力模块（Wasm 组件）         │
│  cat / echo / ls / grep ...  │
└──────────────────────────────┘
```

| 层 | 职责 | 不负责 |
| --- | --- | --- |
| 语法前端 | 词法、语法、AST、错误定位 | 执行、IO、平台差异 |
| 宿主编排 | 解释 AST、调度、状态、平台抽象、权限 | 具体命令语义 |
| 能力模块 | 实现命令/工具语义，发出 WASI 请求 | 权限判断、平台分支 |

## 双契约同源

一个模块编译成**一个** `.wasm`，导出两套接口，共享同一份底层实现：

```text
                 ┌─────────────────────┐
                 │  模块 core 实现      │
                 │  (MoonBit / Rust)   │
                 └──────┬──────┬───────┘
                        │      │
             Shell 适配层      Agent 适配层
             （薄，仅类型转换）  （薄，仅类型转换）
                        │      │
                 command 接口   tool 接口
                        │      │
          Shell 宿主调度      Agent 宿主调用
          （会话授权）        （deny-by-default）
```

三条不变量：

1. **权限裁决只在宿主。** 模块不读 ACL、不判断调用者；它只发请求，宿主决定给不给。
2. **两套语义不共享判断逻辑。** Shell 侧可以假设"用户已授权"；Agent 侧必须假设"尚未授权"。共享底层能力，不共享授权结论。
3. **一个产物、两个入口。** 不允许为了 Agent 单独编译一份逻辑不同的模块。

阶段一只有 `command` 接口；`tool` 接口在阶段二加入，见 [04-contract-agent.md](04-contract-agent.md)，决策记录见 [ADR-0004](adr/0004-dual-contract.md)。

## 宿主内部模块（目标形态）

| 模块 | 职责 | 现状 |
| --- | --- | --- |
| `parser` | 封装 Rable/shrub，产出内部 AST | 未开始 |
| `interp` | 遍历 AST：展开、重定向、管道、控制流 | 未开始 |
| `dispatcher` | 命令名 → 模块路径；参数校验；退出码映射 | 未开始 |
| `registry` | 已安装模块清单与版本 | 未开始 |
| `runtime` | Wasmtime 引擎、组件缓存、Store 生命周期 | 最小版已实现 |
| `caps` | 能力清单解析、授权、WASI ctx 构造 | 未开始 |
| `platform` | 路径、环境、终端、`/dev/null` 等差异 | 未开始 |
| `session` | cwd、变量、环境、函数定义 | 未开始 |

当前代码只覆盖 `runtime` 的最小闭环：

- [crates/shell-core/src/lib.rs](../crates/shell-core/src/lib.rs)：`bindgen!`、`engine()`、`Module::load/exec`；
- [crates/shell-cli/src/main.rs](../crates/shell-cli/src/main.rs)：参数解析、调用、输出转发；
- [wit/shell.wit](../wit/shell.wit)：契约。

## 数据流（目标）

以 `cat a.txt | grep foo` 为例：

1. 语法前端产出管道 AST；
2. 解释器为每段准备输入/输出缓冲（阶段一：宿主内存；阶段三：流式）；
3. 调度器把 `cat` 解析到 `modules/cat/cat.component.wasm`；
4. 宿主为 `cat` 建 Store，按能力授予构造 WASI ctx，调用 `exec(["cat","a.txt"])`；
5. 输出写入管道缓冲，作为 `grep` 的输入（通过 WIT 参数或 stdin 能力，待定，见 [03](03-contract-shell.md)）；
6. 退出码按 Bash 规则合成：管道取最后一段，`set -o pipefail` 取首个非零。

当前实现只覆盖第 4 步的单命令版本。

## 状态与生命周期

- **Engine**：进程级一个，组件编译缓存共享。
- **Store**：当前"每命令一个"，用完即弃，避免模块状态泄漏。
- **模块实例复用**：阶段二评估；若要复用，必须先定义模块是否允许跨调用持有状态。
- **会话**：cwd/env/变量属于会话，不属于模块；通过 WIT 参数或宿主导入传进去，不让模块自己读全局。

## 版本策略

- WIT 包版本（当前 `local:shell@0.1.0`）独立于产品版本；命名空间 `local` 是占位，发布前必须换。
- 破坏性契约变更：升 minor/major、改 world 名，并在 [03](03-contract-shell.md) 登记迁移说明。
- 宿主与模块按 world 名匹配；不靠"字段存在与否"做能力探测。

## 与初始蓝图的差异（摘要）

实测修正集中在运行时 API、MoonBit 构建链与路径假设，完整对照见 [08-module-guide.md](08-module-guide.md) 的"初始化实测修正"一节。
