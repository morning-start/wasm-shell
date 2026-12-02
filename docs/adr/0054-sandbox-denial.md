# ADR 0054: 沙箱模式拒绝外部命令（126）

## 状态

接受（main）

## 背景

`--sandbox` 关闭原生执行后，外部命令名仍会走到 `command not found`（127），
混合管道与后台任务也各自有分支，很容易在某个路径上漏掉判断、静默执行宿主程序。

## 决策

- 在 `Registry` 内集中一个 `denial_for(name, session)` 能力检查；
- 沙箱模式下：wasm 模块、内建、函数照常；
  - PATH 上能解析到的外部命令 → 退出码 126，`wasm-shell: <name>: permission denied: native execution is disabled`；
  - PATH 上也找不到 → 127 `command not found`（保留经典语义）；
- 该检查在管道/后台等所有执行路径之前生效。

## 限制

- 非沙箱模式的未知命令仍走原有 127 路径；
- 尚未对 `.ps1` 等 Windows 专有扩展做单独文案。
