# ADR 0012: minimal background jobs

## 状态

接受（main）

## 决策

- 解析器接受 `&`，映射为 `ListOp::Background`；
- 后台执行仅支持**单个原生命令**（无 pipeline、无重定向）；
- `jobs` 列出 `[id] Running|Done command`；
- `wait` 等待全部，`wait %N` 等待指定 job；
- 内建/wasm/复合命令后台化会被拒绝（exit 2）。

## 限制

- 没有作业控制终端、Ctrl-Z、前后台切换；
- 后台任务不进入 job 表时（非原生命令）直接报错；
- 后台 stdout/stderr 继承宿主，不重定向到 shell；
- 没有作业持久化，退出 shell 后子进程生命周期由 OS 决定。
