# ADR 0033: `jobs -p` / `jobs -l`

## 状态

接受（main）

## 决策

- `jobs -p` 每个任务只输出 PID；
- `jobs -l` 输出任务号、PID、状态、命令；
- 无参数保持原格式 `[id] status<TAB>command`；
- 仍会刷新每个 child 的完成状态。

## 限制

- 支持 `jobs -r` 只看运行中、`jobs -s` 只看停止（当前无停止态，输出为空）；
- 不实现作业控制信号。