# ADR 0009: Interactive terminal via rustyline

## 状态

接受（main）

## 决策

REPL 使用 `rustyline`：

- 行编辑、光标移动、历史；
- 历史写入 `%USERPROFILE%\.wasm-shell_history`（或 `$HOME`）；
- 首词命令补全（内建 + 已注册 wasm 模块）；
- Ctrl-C 清空当前多行缓冲，Ctrl-D 退出；
- 多行未闭合结构继续用 `> ` 续行。

## 后果

- 新增 `rustyline` 依赖；
- 参数补全、路径补全、Job Control 仍未实现；
- 非 TTY 输入（管道/脚本）仍可工作，但不提供编辑体验。
