# ADR 0057: capabilities.json 与组件 digest 绑定

## 状态

接受（main）

## 背景

ADR-0056 让 sidecar 收窄沙箱，但 sidecar 本身可以被换掉：
把 `capabilities.json` 的 `read` 改成 `["*"]` 就能放大申请。

## 决策

- `capabilities.json` 增加可选字段 `digest`（`sha256:<hex>`）；
- 加载时若声明了 digest，就计算组件字节的 sha256 并比对，不一致直接报错；
- **digest 不匹配 → 该模块不作为 Agent 工具暴露**（`load_tool_set` 跳过并打印原因），而不是降级放行；
- 未声明 digest 仍允许（本地开发），但这是明确记录的宽松点；
- sha256 自行实现（FIPS 180-2 向量验证），不引入新的 crate 依赖。

## 限制

- 只绑定组件本体，不绑定 `scripts/` 或构建链；
- 重建模块会让 digest 变化；`scripts/build-module.ps1` 会在构建后自动重写 sidecar 的 `digest` 字段；
- 没有签名，digest 本身也不是可信来源——仍需从可信渠道获取二者。