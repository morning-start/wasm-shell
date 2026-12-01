# ADR 0014: EXIT trap only

## 状态

接受（main）

## 决策

- 支持 `trap 'command' EXIT`、`trap - EXIT`、无参列出；
- EXIT trap 在 `exit` 触发时执行一次，输出合并到原命令；
- 不支持 INT/TERM/ERR，也没有信号注册。

## 后果

- 清理脚本可以依赖 EXIT trap；
- Ctrl-C、ERR trap、子 shell trap 仍未实现；
- 由于没有信号处理，Windows 上 INT 不能可靠捕获。
