# 平台与 Windows

> 状态：草案 v0.2 · 适用阶段：一 · 最后更新：2026-11-29

## 原则

**模块保持平台无关，差异由宿主吸收。** 模块代码里不出现 `#[cfg(windows)]`，不判断盘符，不拼 `\\`；它看到的是统一的路径与环境视图。

## 平台抽象层

宿主内部一个 `platform` 模块（阶段一实现），对外提供：

```rust
trait Platform {
    fn cwd(&self) -> PathBuf;
    fn home(&self) -> Option<PathBuf>;
    fn temp_dir(&self) -> PathBuf;
    fn normalize(&self, path: &str) -> Result<PathBuf>;   // 统一 → 原生
    fn to_wit_path(&self, path: &Path) -> String;          // 原生 → 统一
    fn null_device(&self) -> &'static str;
    fn env_get(&self, key: &str) -> Option<String>;
    fn is_case_insensitive(&self) -> bool;
    fn path_list_separator(&self) -> char;
}
```

模块与 WIT 只见"统一路径"：UTF-8、`/` 分隔、无盘符前缀、以会话 cwd 为根的相对路径优先。

## 当前实现（v0.2，Windows 实测）

- 宿主把**原生 cwd**（如 `E:\Workplace\App\wasm-shell`）交给 `WasiCtxBuilder::preopened_dir`，guest 侧只看到 preopen 名 `.`；盘符和反斜杠不过边界。
- 模块面向 POSIX 路径：`cat src/main.rs` 可用；`\` 不做自动改写，当前按普通字符处理。
- 绝对路径（`C:/Windows/win.ini`）与 `..` 越界都返回 `permission denied`，退出码 1——由 wasmtime 的 preopen 路径解析拒绝，不是宿主字符串拼接。
- 已跑通：`cat README.md`（UTF-8 中文正常）、二进制文件逐字节输出、缺失文件 exit 1；`ls` 的 Unicode/带空格文件名、`-a` 与排序。
- 多挂载用 `--allow-dir C:\data=/data[:rw|:ro]`：宿主原生路径进 preopen，guest 仍是 `/data`；`--write` 让 cwd 可写。
- 重定向写文件走宿主 `std::fs`，先 canonicalize 再校验前缀；Windows 保留名/长路径策略仍待平台层。
- `/dev/null` 已映射到 Windows `NUL`/Unix `/dev/null`，`> /dev/null` 与 `< /dev/null` 可用。
- 长路径：`canonicalize_host` 在 `canonicalize()` 失败时回退到 `\\?\` / `\\?\UNC\` 扩展前缀，超过 MAX_PATH 的 sandbox root 可用。
- `/tmp`：CLI 默认把 OS 临时目录以只读挂载到 guest `/tmp`；需要写时用 `--allow-dir <temp>=/tmp:rw` 覆盖。
- 尚未做：UNC 路径测试。

## 路径规则

| 情形 | 处理 |
| --- | --- |
| 盘符 `C:\a\b` | **阶段一拒绝**（无盘符映射）；后续由平台层映射为 preopen 内相对路径 |
| UNC `\\server\share` | 阶段一不支持，报错；阶段二评估映射为 preopen |
| 大小写 | 宿主按平台判断；模块不假设大小写敏感 |
| `..` | **已实现**：WASI preopen 路径解析拒绝逃逸（实测 `permission denied`） |
| 长路径（>260） | 宿主导入 `\\\\?\\` 前缀后调用系统 API；WIT 层不感知 |
| 保留名 `CON`/`NUL`/`AUX`/`COM1` | 宿主拒绝作为普通文件名创建 |
| `/dev/null` | 宿主映射为 `NUL`；模块不可见 |
| `/tmp` | 宿主映射到 `%TEMP%`；仅在内置命令层生效 |
| `PATH` 分隔符 | `;`（Windows）/`:`（Unix），由平台层给，解析器不硬编码 |

## 行尾与编码

- 脚本读取：保留原始字节，解析器同时接受 `\n` 与 `\r\n`；错误位置按字符计数。
- 输出：不做隐式 CRLF 转换；需要 CRLF 的脚本自己处理或由宿主后续提供选项。
- 重定向写文件：默认二进制安全（阶段一字符串契约下，文本输出按 UTF-8）。
- 控制台：启用 VT 序列（Windows 10+），否则 ANSI 颜色自动关闭。

## 环境变量

- Windows 环境变量大小写不敏感；宿主保留首次出现的拼写，查找时忽略大小写。
- `HOME` 在 Windows 上可能不存在，用 `USERPROFILE` 回退；`PWD` 由会话维护，不信任继承值。
- 不把 `PATH` 直接交给模块；模块只能按能力清单读取指定变量。

## 明确不支持（Windows 与其他平台一致）

- 信号（`SIGTERM`/`SIGKILL`）与基于信号的作业控制；
- TTY ioctl、终端尺寸变化事件（可后续提供快照）；
- 文件可执行位、Unix 权限位语义；
- `/proc`、`/sys`、设备文件；
- 符号链接创建（读取按平台能力，写入默认拒绝）。

## 测试矩阵

| 平台 | 版本 | 必测 |
| --- | --- | --- |
| Windows | 10/11 x64 | 路径、`NUL`、CRLF 脚本、VT 终端 |
| Linux | 主流发行版 x64 | 差分测试基线 |
| macOS | 14+ | 基础冒烟（阶段一末） |

## 待定

- 统一路径是否允许模块看到绝对路径（倾向：只给 preopen 内相对路径）；
- 网络路径/UNC 的支持范围；
- 是否提供 `--unix-paths` 兼容开关。决策前先补 [ADR-0007](adr/0007-windows-platform-layer.md) 的细节。