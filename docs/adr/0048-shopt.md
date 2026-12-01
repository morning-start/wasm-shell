# ADR 0048: `shopt` and `nullglob`

## 状态

接受（main）

## 决策

- `shopt` 无参数列出 `dotglob`/`nullglob` 状态；
- `shopt -s dotglob` 让 `*` 匹配隐藏文件；
- `shopt -s failglob`：未匹配的 glob 直接报错（`pattern: no match`，退出码 1）；
- `shopt -q NAME` 仅查询，开启返回 0、关闭返回 1；
- `shopt -s nullglob` 开启：未匹配的 glob 展开为空字段；
- `shopt -u nullglob` 关闭：保持原文（默认）。

## 限制

- 只支持 `nullglob`/`dotglob`/`failglob`，其他选项名返回 1；
- 不实现 `extglob`；
- 默认 `*` 仍跳过隐藏文件。