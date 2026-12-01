# ADR 0016: Windows long paths and UNC

## 状态

接受（main）

## 决策

- `canonicalize_host` 在 `canonicalize()` 失败时补 `\\?\` 或 `\\?\UNC\` 前缀再试；
- 沙箱根、`cd`、原生命令 cwd 因此可以超过 MAX_PATH；
- 原生参数中的 Windows 路径必须加引号，否则反斜杠会被 shell 当转义；
- `cmd` 不接受 `C:/...` 作为路径参数，Windows 路径请用引号包住的反斜杠形式。

## 验证

- `tests/windows_paths.rs` 创建超过 260 字符的目录，原生命令 `cmd /C cd` 正常进入。

## 限制

- UNC 真实网络共享未在当前环境验证；只验证了前缀生成逻辑；
- 未实现 Job Object/受限令牌；
- 长路径测试依赖 Windows 扩展路径 API，非 Windows 跳过。
