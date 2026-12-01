# ADR 0045: `trap -p`

## 状态

接受（main）

## 决策

- `trap -p` 输出所有已注册 trap；
- `trap -p SIG` 只输出该信号；
- 格式 `trap -- 'command' SIG`；
- 不修改 trap 表。

## 限制

- `trap -l` 输出支持的信号名列表。
- 信号名大小写不敏感仅用于过滤。