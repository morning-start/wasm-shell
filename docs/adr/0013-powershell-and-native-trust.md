# ADR 0013: PowerShell scripts and native trust boundary

## 状态

接受（main）

## 决策

- 原生解析识别 `.ps1`（直接路径或 PATHEXT），通过
  `powershell -NoProfile -ExecutionPolicy Bypass -File <script> args...` 执行；
- `PATHEXT` 缺少 `.PS1` 时自动补上；
- 原生命令（含 `.exe/.cmd/.bat/.ps1`）**不在 wasm 沙箱内**；
- `--sandbox` 禁用所有原生 fallback，只允许内建 + wasm；
- 文档明确：普通模式等同用户 Shell，不可信脚本/Agent 用 `--sandbox`。

## 后果

- `.ps1` 可以像普通命令一样调用；
- `.ps1` 的能力完全取决于 PowerShell 进程，不受 capabilities 约束；
- 未实现 Job Object/受限令牌；Windows 原生层还不是安全沙箱。
