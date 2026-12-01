# ADR 0020: Ctrl-C and INT trap

## 状态

接受（main）

## 决策

- `ctrlc` 安装进程级 Ctrl-C handler，写入 `shell_core::interrupt` 的原子 flag；
- 前台原生命令改为轮询 `try_wait`，每 10ms 检查 flag；
- 中断时 `child.kill()`，退出码 130，stderr 追加 `interrupted`；
- 命令以 130 结束时执行 `trap ... INT`；
- 使用 stdout/stderr reader 线程避免管道阻塞。

## 验证

- `tests/interrupt.rs`：设置 flag 后执行 `cmd`，断言 INT trap 执行、命令未运行、退出码 130。

## 限制

- 只覆盖前台单个原生命令；pipeline/后台命令不轮询 flag；
- 内建/wasm 长循环不可中断；
- 没有 TERM/ERR trap；
- Ctrl-C 在 rustyline 编辑时由 rustyline 自行处理。
