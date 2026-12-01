# ADR 0029: CLI streaming execution

## 状态

接受（main）

## 决策

- 新增 `Registry::run_line_streaming`；
- CLI 的 `-c`、脚本、REPL 改用它；
- 当整行是单个 pipeline 且展开后全为原生命令时，直接 spawn，最后一级 stdout/stderr 继承终端；
- 最后一级只带一个 `>`/`>>`、`2>`/`2>>`，或 `> f 2>&1` 组合时，对应流直接写入文件，不经过内存缓冲；
- 最后一级带 `< in`（可再带 `> out`）时，stdin 直接接文件；
- 其他情况回退到 `run_line_in_session`，再把结果写 stdout/stderr；
- 流式路径同步 `session.last_status`，中断时返回 130。

## 结果

- 原生大输出不再进入 `Vec<u8>`，CLI 可实时看到输出；
- 含 wasm/内建的混合管道仍走缓冲路径；here-doc 仍缓冲；`2>&1` 支持 `> f 2>&1` 与 `2>&1 > f` 两种顺序；输入重定向支持单独或与输出重定向组合。

## 限制

- 流式路径不执行 EXIT trap/内建退出逻辑（这些命令不走原生路径）；
- 最后一级被中断时其余阶段被 kill；
- REPL 中流式输出与提示符的刷新由终端处理。