# ADR 0022: scalar substring expansion

## 状态

接受（main）

## 决策

- 支持 `${name:offset}` 和 `${name:offset:length}`；
- 按 Unicode 字符计数，不按字节；
- offset 超出长度返回空；length 省略取到末尾；
- 数组切片 `${a[@]:...}` 优先匹配，标量切片只处理不含 `[` 的名字。

## 限制

- 不支持负 offset/length；
- 不支持 `${name: -1}` 的空白写法；
- 不处理 `$@` 等特殊参数切片。
