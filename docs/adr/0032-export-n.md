# ADR 0032: `export -n`

## 状态

接受（main）

## 决策

- `export -n NAME...` 从导出表移除变量，但保留 shell 变量值；
- 变量本身仍可通过 `$NAME` 读取；
- `export` 无参列表不再显示该变量。

## 限制

- 不实现 `export -p`/`export -f`；
- 原生子进程仍继承宿主环境，导出表只追加/移除差异（后续可改为显式 env）。
