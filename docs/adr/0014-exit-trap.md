# ADR 0014: EXIT trap only

## 状态

接受（main）

## 决策

- 支持 `trap 'command' EXIT`、`trap 'command' INT`、`trap - SIGNAL`、无参列出；
- EXIT trap 在 `exit` 触发时执行一次，输出合并到原命令；
- INT 通过全局 interrupt flag 实现，仅覆盖前台原生命令；TERM/ERR 仍未实现。

## 后果

- 清理脚本可以依赖 EXIT trap；
- Ctrl-C、ERR trap、子 shell trap 仍未实现；
- 由于没有信号处理，Windows 上 INT 不能可靠捕获。