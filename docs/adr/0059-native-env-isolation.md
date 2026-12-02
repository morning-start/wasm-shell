# ADR 0059: 原生子进程不再继承宿主环境

## 状态

接受（main）

## 背景

原生 PATH 命令由 `ProcessCommand::new` 启动，只加了 `envs(exported)`。
`envs` 是**追加**语义，宿主进程的完整环境仍然会被子进程继承，
于是 `WASM_SECRET=...` 这类变量会出现在每一个 `cmd`/`ping`/`powershell` 里。
实测：`$env:WASM_SECRET="leaked-value"; shell-cli -c "cmd /C echo %WASM_SECRET%"` 输出 `leaked-value`。

## 决策

- 先 `env_clear()`，再只放回两类变量：
  1. 会话 `export` 的变量；
  2. Windows 运行必需的少量系统变量（`SystemRoot`、`SystemDrive`、`windir`、`TEMP`、`TMP`、`PATHEXT`、`COMSPEC`、`PATH`）；
- 系统变量的白名单是**平台细节**，不暴露给会话，也不会被模块看到。

## 限制

- 白名单是硬编码的；将来若要更严格，可改为显式 `--pass-env`；
- WASI 侧不受影响：模块本来就只 import `wasi:filesystem/*`，看不到 env/clock/random；
- `PATH` 仍在白名单里，否则无法解析命令；这与 `--sandbox` 关闭原生执行是两条独立的控制。
