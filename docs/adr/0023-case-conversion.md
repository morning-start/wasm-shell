# ADR 0023: case conversion expansion

## 状态

接受（main）

## 决策

- 支持 `${x^^}` 全大写、`${x,,}` 全小写；
- 支持 `${x^}` 首字符大写、`${x,}` 首字符小写；
- 名字必须是普通标识符；
- 不支持 pattern 形式（`${x^^[a-z]}`）。

## 限制

- 仅 ASCII/普通 Unicode 大小写转换，不处理 locale；
- 不改写变量本身。
