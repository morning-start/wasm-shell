# ADR 0033: `jobs -p` / `jobs -l`

## 状态

接受（main）

## 决策

- `jobs -p` 每个任务只输出 PID；
- `jobs -l` 输出任务号、PID、状态、命令；
- 无参数保持原格式 `[id] status<TAB>command`；
- 仍会刷新每个 child 的完成状态。

## 限制

- 不实现 `jobs -r`/`-s` 过滤；
- 不实现作业控制信号。
