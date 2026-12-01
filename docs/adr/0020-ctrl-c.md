# ADR 0020: Ctrl-C and INT trap

## 状态

接受（main）

## 决策

- `ctrlc` 安装进程级 Ctrl-C handler，写入 `shell_core::interrupt` 的原子 flag；
- 前台原生命令改为轮询 `try_wait`，每 10ms 检查 flag；
- 原生 pipeline 的最后一级也用同一轮询；中断时 kill 最后一级并 kill 其余阶段；
- 中断时 `child.kill()`，退出码 130，stderr 追加 `interrupted`；
- 命令以 130 结束时执行 `trap ... INT`；
- 使用 stdout/stderr reader 线程避免管道阻塞。

## 验证

- `tests/interrupt.rs`：设置 flag 后执行 `cmd`，断言 INT trap 执行、命令未运行、退出码 130；原生 pipeline 同样返回 130。

## 限制

- 只覆盖前台命令；后台任务不轮询 flag；
- 内建/wasm 长循环不可中断；
- 没有 TERM/ERR trap；
- Ctrl-C 在 rustyline 编辑时由 rustyline 自行处理。