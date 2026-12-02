# Agent 工具契约（草案）

> 状态：草案 v0.2 · 适用阶段：二 · **宿主桥接已实现**（见 [ADR-0055](adr/0055-agent-bridge.md)），WIT world 方案已放弃

## 为什么需要第二套契约

Shell 用户敲下命令时，意图是显式的；Agent 在 LLM 推理下选择工具时，意图可能来自被污染的内容（prompt injection）。两者如果共用一套"默认允许"的权限模型，Agent 场景就等于把 Shell 的隐含信任借了出去。

结论：**共享实现，不共享授权**。模块导出两套薄适配层，宿主按调用者类型选择不同的裁决路径。决策见 [ADR-0004](adr/0004-dual-contract.md)。

## 已放弃：双 world 组件

原草案要求同一组件导出 `agent-tool` world。实测 wit-bindgen 一次只生成一个 world、组件只能嵌入一个，故改为**宿主桥接**：模块仍是单一 Shell 契约，Agent 调用复用 `Module::exec`，只替换授权路径。

## world 草案（仅存档）

```wit
package local:agent@0.1.0;

interface tool {
    record tool-descriptor {
        name: string,
        description: string,
        input-schema: string,   // JSON Schema，字符串形式，保持 WIT 稳定
    }

    record tool-result {
        content-json: string,
    }

    variant tool-error {
        invalid-input(string),
        failed(string),
    }

    list: func() -> list<tool-descriptor>;
    call: func(name: string, input-json: string) -> result<tool-result, tool-error>;
}

world agent-tool {
    export tool;
}
```

设计取舍：

- **JSON-in / JSON-out**：工具参数演进快，逐字段写进 WIT 会导致频繁破坏性变更；用 JSON 字符串 + `input-schema` 描述，把 schema 校验放到宿主/调用方。代价是 WIT 层失去静态类型，必须靠测试与 schema 兜底。
- **`denied` 不在错误变体里**：模块不做授权，也就不该有"被拒绝"这个返回值；拒绝发生在调用之前，由宿主返回给调用方。
- **一个模块可以有多个工具**：`list` 返回描述符列表，`call` 按名字分发；单工具模块也走同一形状。

## capabilities.json（sidecar）

模块旁挂一份声明；**声明不是授权**，只是申请。宿主按它决定提示用户什么、构造什么 WASI ctx。

```json
{
  "name": "cat",
  "version": "0.1.0",
  "module": {
    "oci": "ghcr.io/example/wasm-shell/cat:0.1.0",
    "digest": "sha256:..."
  },
  "interfaces": {
    "shell": "local:shell/command@0.1.0",
    "agent": "local:agent/tool@0.1.0"
  },
  "permissions": {
    "fs": { "read": ["."], "write": [] },
    "env": ["LANG"],
    "net": [],
    "clock": false,
    "random": false
  },
  "limits": { "fuel": 10000000, "memory-mb": 64, "wall-ms": 5000 }
}
```

| 字段 | 含义 | 默认 |
| --- | --- | --- |
| `permissions.fs.read/write` | 申请的路径；`.` 表示调用方 cwd，不接受绝对路径 | 空 = 无文件系统 |
| `permissions.env` | 可读取的环境变量名 | 空 |
| `permissions.net` | 可访问的主机/端口 | 空 = 无网络 |
| `permissions.clock`/`random` | 是否允许读时钟/随机数 | false |
| `limits.*` | 宿主强制上限，模块不能自行放宽 | 宿主配置优先 |

约定：**没有写进清单的能力一律不授予**（deny-by-default）。清单本身不参与运行时判断，运行时只看宿主构造的 ctx。

## 裁决流程

```text
Agent 请求调用 tool X
  1. 查注册表：X 是否存在、digest 是否匹配
  2. 读 capabilities.json → 得到申请集合
  3. 宿主策略：默认拒绝；交互式宿主弹窗；CI 用预置策略文件
  4. 构造 WASI ctx（preopen 白名单、无网络、受限 fuel/内存）
  5. 实例化 → call() → 结果回传
  任一步失败：返回结构化拒绝原因，不调用模块
```

## 凭据处理

- 凭据**不进入模块命令行/环境变量**，也不整块写进线性内存。
- 需要认证时，由宿主提供按请求的 import（短期 token），模块只能"用"，不能"读出来存起来"。
- 日志与错误信息默认脱敏；调试模式需显式开启并提示风险。

## OCI 发布（阶段二）

制品形态（草案，尚未定稿）：

- artifact type：`application/vnd.wasm.component.v1+wasm`；
- layers：组件本体 + `capabilities.json`；
- 注解：`org.opencontainers.image.source`、`dev.wasm-shell.wit`；
- 引用方式：必须带 digest，不允许只用 tag；
- 签名：阶段二末评估 cosign / sigstore，先做 digest 固定。

拉取是**显式动作**：Shell 里需要 `wasm-shell install <source> --name <n> --digest sha256:<hex>`，Agent 宿主由策略决定；不做后台静默更新。

已实现（[ADR-0058](adr/0058-install-digest.md)）：传输交给外部工具，安装强制校验 digest——无 digest、digest 不符、产物无法加载、名字含路径分隔符，全部拒绝且不落盘。

## Shell 与 Agent 的对照

| 维度 | Shell 调用 | Agent 调用 |
| --- | --- | --- |
| 调用者意图 | 用户显式输入 | LLM 推理，可能被注入 |
| 默认权限 | 会话内已授权（仍受能力限制） | deny-by-default |
| 授权时机 | 安装/首次使用时 | 每次调用或策略预授权 |
| 输入来源 | argv / 管道 | JSON（可能来自不可信内容） |
| 输出用途 | 终端 / 管道 | 回填给模型，需防注入 |
| 失败语义 | 退出码 | 结构化错误，模型可读 |

## 已实现（v0.2）

- `shell_core::agent`：`ToolPolicy`（默认 `deny_all()`）、`ToolInput`（`{"args":[...],"stdin":"..."}`）、`call_tool`、`list_tools`、`outcome_json`；
- 拒绝是结构化的 `Denial`（`NotApproved`/`NoSandbox`/`UnknownTool`），CLI 退出码 126；
- CLI 演示：`shell-cli --agent-list`、`echo '{"args":["hi"]}' | shell-cli --agent-call echo -`；
- 测试 `tests/agent_tool.rs` 覆盖默认拒绝、批准后执行、未知工具、沙箱越界、输入校验；
- `capabilities.json` 已实现（[ADR-0056](adr/0056-capabilities.md)）：只做**收窄**，未知字段报错，未申请文件系统即无挂载；
- `modules/cat/capabilities.json` 是第一个真实 sidecar；
- sidecar 可声明 `digest`，不匹配则模块**不从 Agent 工具表中暴露**（[ADR-0057](adr/0057-capability-digest.md)）。

## 待定问题

1. 一个组件同时导出 `command` 与 `tool` 时，world 是合并还是并列？倾向：保持两个独立 world，模块同时导出两个接口。
2. ~~`capabilities.json` 放 sidecar 还是组件 custom section？~~ **已决**（[ADR-0062](0062-capabilities-embedding.md)）：两者都支持，**嵌入优先**（`load_any`），嵌入代价约 136 字节；签名仍后置。
3. 工具描述符是否带版本号与弃用标记？倾向带，便于 Agent 宿主做迁移。
4. 输出注入防护（转义/截断）放在宿主还是调用方？倾向宿主统一处理。

## 验收（阶段二）

- 同一 `cat` 组件：Shell 能跑 `cat a.txt`，Agent 宿主能通过 MCP 调用 `cat` 且被拒绝时给出可读原因；**已实现**（[ADR-0060](adr/0060-mcp-server.md)：`shell-cli --mcp`，stdio JSON-RPC，`WASM_SHELL_MCP_ALLOW` 显式批准）
- 发布/拉取走 OCI，digest 校验失败必须拒绝加载；
- 空权限清单的模块无法读文件、无法联网（负向测试）。