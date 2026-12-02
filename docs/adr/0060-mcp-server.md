# ADR 0060: MCP stdio 服务器

## 状态

接受（main）

## 背景

阶段二验收要求「Agent 宿主能通过 MCP 调用 `cat`，被拒绝时给出可读原因」。
前几轮已经把 `call_tool` / `capabilities` / `install` 做齐，缺的只是一个 MCP 入口。

## 决策

- `shell-cli --mcp` 以 stdio 上的换行分隔 JSON-RPC 提供服务；
- 只实现三个方法：`initialize`、`tools/list`、`tools/call`；
- 其它方法返回 `-32601`，坏 JSON 返回 `-32700`，参数错误返回 `-32602`——**不静默忽略**；
- 通知（无 `id`）不回复，符合 JSON-RPC 语义；
- 授权沿用同一套 `ToolPolicy`：默认 deny-all，只有 `WASM_SHELL_MCP_ALLOW=cat,echo` 里列出的工具才会被批准；
- 被拒绝时 `tools/call` 返回 `isError: true` 且文本里带 `denied` 原因，模型可读。

## 限制

- 只支持 stdio 传输，没有 HTTP/SSE；
- 未实现 `resources`/`prompts`/`sampling`；
- 批准列表来自环境变量，没有策略文件；
- 没有并发：一次处理一行。
