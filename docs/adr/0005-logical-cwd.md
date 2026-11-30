# ADR 0005: 逻辑 cwd 与固定挂载

状态：已接受（2026-11-30）

## 背景

WASI preopen 在组件实例化前固定，模块的相对路径由 wasmtime 按 `.` preopen 的 host 解析。
REPL 需要 `cd`/`pwd`，但不能动态改 preopen 列表，也不能让 `cd ..` 逃出 root。

## 决定

- `Sandbox` 保留 `root_host`（原始 `.` 挂载）与一组 `Mount`；
- `Session.cwd` 保存 guest 逻辑路径（`/`、`/sub`）；
- 每条命令用 `Sandbox::with_cwd(cwd)` 派生一个副本：只改 `.` 挂载的 host，绝对挂载不变；
- `cd` 只接受 root 内的目录；`..` 在 root 处饱和；`cd /data` 这类绝对挂载暂不支持；
- 模块、glob、重定向、`test` 都使用派生后的 sandbox，因此相对路径一致；
- `pwd` 输出逻辑路径，不是 host 路径。

## 后果

- 每条命令多一次 `canonicalize`；可接受；
- 命令替换创建子 Session 时复制 `cwd`，不再丢失当前目录；
- `cd` 不改变绝对挂载的语义，也不支持跨挂载 `cd`；
- 后续若支持 `cd /data`，需要区分“root 相对”和“挂载绝对”两种路径。
