# ADR 0024: default-value parameter expansion

## 状态

接受（main）

## 决策

- 支持 `${x:-word}`、`${x-word}`；
- 支持 `${x:+word}`、`${x+word}`；
- 支持 `${x:?message}`、`${x?message}`（不满足时报错）；
- 带 `:` 的形式把空字符串视为未设置，不带 `:` 只判断是否已设置；
- word 目前按字面量处理，不再递归展开。

## 限制

- 不支持 `${x:=word}`/`${x=word}`（需要可写变量表）；
- default word 不能嵌套展开；
- 不支持 pattern 形式。
