# ADR 0055: Agent 调用走宿主桥接（而非双 world 组件）

## 状态

接受（main）

## 背景

原计划让同一组件同时导出 `shell-member` 与 `agent-tool` 两个 world。实测走不通：
wit-bindgen 一次只生成一个 world 且总是写 `./gen`；一个组件只能链接并嵌入一个 world。
强行多 world 会让 `component new` 找不到导出，并让其它模块运行时 panic。

## 决策

- 模块保持**一个** Shell 契约（`shell-module` / `shell-guest`），不新增 world；
- Agent 路径在宿主侧桥接：`shell_core::agent::call_tool` 用同一份 `Module::exec` 执行；
- **共享实现，不共享授权**：授权完全由 `ToolPolicy` 决定，默认 `deny_all()`；
- 调用者必须显式 `allow(<tool>, <sandbox>)`，拒绝返回结构化 `Denial`，不返回退出码；
- 输入按 `{"args":[...],"stdin":"..."}` JSON 解析，未知字段直接拒绝。

## 限制

- 尚未接入 `capabilities.json` sidecar；
- MCP 通道未接入；CLI 只提供 `--agent-list` / `--agent-call <tool> -` 用于演示；
- Windows argv 会把 JSON 里的引号吃掉，故 `--agent-call` 从 stdin 读输入。
- 输出为 lossy UTF-8 文本，二进制结果仅保留替换字符。