# ADR 0056: capabilities.json 只做收窄，不做放宽

## 状态

接受（main）

## 背景

Agent 桥接已具备 deny-by-default 策略，但策略里的沙箱完全由调用方给出，
模块自己"申请什么"还没有进入计算。文档 04 里定义了 `capabilities.json` 的字段，一直没有实现。

## 决策

- `Capabilities::parse` 解析 sidecar，**未知字段直接报错**（拼错字段不能悄悄放宽申请）；
- `Capabilities::load` 读组件旁的 `capabilities.json`，没有就返回 `None`；
- `Capabilities::narrow(host_sandbox)`：
  - 未申请 `fs` → 不给任何挂载；
  - 申请的路径覆盖某个挂载才保留；
  - 只有宿主的挂载本身可写、且模块申请了写，才给读写；
- **声明永不放大授权**：sidecar 只能缩小宿主已给的沙箱；
- CLI `--agent-call` 走这条收窄路径。

## 限制

- `env`/`net`/`clock`/`random` 目前只解析，不参与裁决（宿主本来就不授予）；
- 未校验 `version` 与组件实际 WIT 版本是否一致；
- 没有对 sidecar 做 digest 绑定，防篡改要等 OCI 阶段。
