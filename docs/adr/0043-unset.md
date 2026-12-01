# ADR 0043: `unset` builtin

## 状态

接受（main）

## 决策

- `unset NAME...` 删除变量并从导出表移除；
- `unset -v NAME...` 只删变量；
- `unset -f NAME...` 删除 shell 函数；
- 找不到时不报错（与 Bash 一致）。

## 限制

- 不支持 `unset -n`；
- 不处理数组元素级 unset。
