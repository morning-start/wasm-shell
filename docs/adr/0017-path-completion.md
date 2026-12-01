# ADR 0017: path completion for arguments

## 状态

接受（main）

## 决策

- REPL 的首词补全保留（内建 + wasm 模块）；
- 参数位置补全当前 cwd 下的相对路径；
- 目录候选追加 `/`；
- 每次命令执行后，用 `registry.sandbox().with_cwd(session.cwd)` 同步 helper 的 host cwd；
- 不补全以 `-` 开头的选项、含 `$` 的词、绝对 guest 路径。

## 限制

- 只做一层目录列举，不递归；
- 不处理引号内的路径；
- 不补全变量名、命令选项。
