# ADR 0046: `disown`

## 状态

接受（main）

## 决策

- `disown %N` 从任务表移除任务，不等待、不 kill；
- `disown` 无参数移除所有任务；
- 子进程继续运行，但 shell 不再 `wait`/`jobs` 管理它；
- 找不到任务返回 1。

## 限制

- 进程仍在 Registry 的 Job Object 内，shell 退出时仍会被 kill；
- 不实现 `disown -h`/`-a`。
