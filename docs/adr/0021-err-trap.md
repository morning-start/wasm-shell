# ADR 0021: ERR trap

## 状态

接受（main）

## 决策

- `trap ... ERR` 在简单命令以非零退出、且不在条件上下文时执行一次；
- `if/while` 条件里的命令不触发 ERR；
- `&&`/`||` 列表项不触发 ERR；
- `err_trap_running` 防止 trap 命令递归；
- trap 输出合并到原命令，`$?` 恢复为失败命令的退出码。

## 限制

- 没有完整的 Bash ERR 语义（函数、子 shell、`set -E` 传播）；
- trap 命令本身的失败不会再次触发；
- 只支持单条命令字符串。
