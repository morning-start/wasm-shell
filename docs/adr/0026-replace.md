# ADR 0026: literal string replacement

## 状态

接受（main）

## 决策

- 支持 `${x/pat/repl}` 替换第一次匹配；
- 支持 `${x//pat/repl}` 替换全部；
- pattern/repl 目前按字面量处理；
- pattern 为空时不替换，避免意外删除。

## 限制

- 不支持 glob/字符类 pattern；
- 不支持 `#`/`%` 锚点；
- repl 不递归展开。
