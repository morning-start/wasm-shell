# ADR 0053: `RANDOM` and `SECONDS`

## 状态

接受（main）

## 决策

- `RANDOM`：每条命令执行前用 xorshift 推进一次，取值 0..32767；
- `SECONDS`：从 `Session::new` 起算的整秒数；
- 两者都在 `exec_items_cond` 的每条命令前刷新；
- 赋值给 `RANDOM` 会写入种子位（当前允许，不特殊处理）。

## 限制

- 不实现 `SRANDOM`；
- `RANDOM` 不是密码学安全随机源；
- `SECONDS` 只在命令边界更新，循环内不会变化。
