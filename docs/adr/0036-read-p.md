# ADR 0036: `read -p`

## 状态

接受（main）

## 决策

- `read -p PROMPT` 把 PROMPT 写入 stderr，再从 stdin 读一行；
- `-p` 后面缺少参数时返回 2；
- `-r` 仍被忽略（当前已默认不处理反斜杠）；
- EOF 时仍追加 `read: unexpected end of file`。

## 限制

- 不支持 `-n`/`-t`/`-s`；
- 提示符在命令结束后才随 stderr 输出（非交互场景）。
