# ADR 0010: source and read compatibility

## 状态

接受（main）

## 决策

- `source FILE [args...]` 和 `.` 在当前 Session 中执行文件，变量/函数/cwd 修改保留；
- 位置参数 1..9 临时替换，执行后恢复；
- 文件路径受当前 sandbox/cwd 约束；
- `read [-r] NAME...` 从当前 pipeline 输入读取一行，按空白分配到变量；无变量名时写 `REPLY`；EOF 返回 1 并输出提示。

## 限制

- 未实现 IFS、反斜杠续行、`read -p`/`-n`/`-t`；
- source 的 `return` 只结束当前文件执行，不穿透外层函数；
- 位置参数只支持 1..9。
