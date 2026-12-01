# ADR 0008: Native PATH execution for the Windows Bash mainline

## 状态

接受（main，0.4.0 方向）

## 背景

wasm 模块适合沙箱和 Agent 工具，但不能替代 Bash：真实脚本依赖 git、npm、python、cargo 等原生程序。主线调整为在 Windows 上直接运行、兼容 Bash 语法的 Shell。

## 决策

执行器分三层：

1. 内建命令（cd/export/set/...）；
2. wasm 模块（cat/ls/grep/echo 等）；
3. 原生 PATH 命令（Windows CreateProcess / Unix fork+exec）。

普通模式默认允许原生命令；`--sandbox` 关闭原生 fallback，只允许内建 + wasm。模块与原生命令同名时，模块优先。

## 后果

- 原生命令不在 wasm 沙箱内；安全边界由模式/策略决定。
- 需要补 PATHEXT/.cmd/.bat、流式管道、真实 cwd、环境变量、交互式终端、作业控制。
- 流式管道覆盖“展开后全部是原生命令”的 pipeline（变量、引号可用）；含 glob/重定向/内建/wasm 的 pipeline 仍走缓冲路径。
- wasm 模块仍可独立作为 Agent 能力层，但不承担“执行一切”。