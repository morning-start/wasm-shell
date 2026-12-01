# ADR 0034: `wait -n`

## 状态

接受（main）

## 决策

- `wait -n` 等待任意一个后台任务结束，返回它的退出码并移除该任务；
- 输出 `[id] Done<TAB>command`；
- 没有任务时返回 0；
- 收到 Ctrl-C 时返回 130。

## 限制

- 支持 `wait PID` 按 child PID 等待；
- 不实现 `wait -f`/`-p`；
- 轮询间隔 10ms；
- 不支持作业控制信号。