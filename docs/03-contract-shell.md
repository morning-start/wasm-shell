# Shell 命令契约

> 状态：草案 v0.3 · 适用阶段：一 · 契约真源：[wit/shell.wit](../wit/shell.wit) · 最后更新：2026-11-29

## 现状

```wit
package local:shell@0.2.0;

interface command {
    record command-output {
        stdout: list<u8>,
        stderr: list<u8>,
        exit-code: u32,
    }
    exec: func(args: list<string>, stdin: list<u8>) -> result<command-output, string>;
}

world shell-module {
    export command;
}

// 需要文件系统的模块用这个 world；宿主侧的 shell-module 保持不变。
world shell-guest {
    import wasi:filesystem/types@0.2.12;
    import wasi:filesystem/preopens@0.2.12;
    import wasi:io/streams@0.2.12;
    export command;
}
```

任何导出 `local:shell/command` 的组件，都是一个可被调度的命令。当前实现：`cat`、`echo`、`ls`、`grep`（注册表按 `modules/<name>/<name>.component.wasm` 发现）。`cat`、`ls`、`grep` 使用 `shell-guest` world，通过 WASI filesystem 访问 preopen。

## 语义约定（v0.2）

| 项 | 约定 |
| --- | --- |
| `args` | 完整 argv，`argv[0]` 是程序名；宿主按组件文件名补上（`cat.component.wasm` → `cat`） |
| `stdin` | 上游管道的全部字节；无上游时为空数组。管道是字节流，宿主不做文本解码 |
| `stdout`/`stderr` | 字节串，二进制安全；当前一次性返回（缓冲在宿主内存），流式留到阶段三 |
| 字符串编码 | 组件边界的 `string`（argv）是 UTF-8；MoonBit 内部是 UTF-16，靠 `wasm-tools component embed --encoding utf16` 转码。模块产出字节时用 `@utf8.encode(...)`，不要用 `String::to_bytes`（那是 UTF-16 字节） |
| `exit-code` | WIT 是 `u32`；宿主映射到 Shell 的 0–255，超过 255 按 255 处理 |
| `Ok(output)` | 命令正常执行完毕（退出码可非零，如 `grep` 未匹配） |
| `Err(message)` | 模块**无法产出结果**的异常（参数非法、内部错误）；宿主映射为退出码 70 并把 message 写 stderr。**不要用 Err 表达"命令失败"**，那属于 `exit-code` |

区分 `Err` 与 `exit-code` 是硬约定：前者是"模块坏了/调用错了"，后者是"命令跑了，结果如此"。混用会让管道、`if`、`&&` 的语义失真。

## 管道语义

`cmd1 | cmd2 | cmd3` 由宿主执行：

1. `cmd1` 用调用方传入的 stdin；
2. `cmd1.stdout` 作为 `cmd2.stdin`，依此类推；
3. 所有命令的 stderr 按顺序收集，直接写终端（`|&` 暂不支持）；
4. 整条管道的 stdout 是最后一条命令的 stdout；
5. 退出码取最后一条命令（bash 默认语义；`set -o pipefail` 留在阶段三）。

中间结果全部缓冲在宿主内存里，没有 OS pipe，也没有流式背压。这是阶段一的已知限制，长输出会占内存。

## WASI 导入与沙箱（v0.3 起）

模块要读文件，import 的是标准 WASI（当前 0.2.12），不是自定义文件接口。宿主在每次调用时构造独立的 WASI 上下文：

- `WasiCtxBuilder::preopened_dir(cwd, ".", FsPerms::ReadOnly)`：只有会话 cwd 一个只读 preopen；
- 没有环境变量、没有网络、没有写权限；
- 宿主 `Linker` 用 `wasmtime_wasi::p2::add_to_linker_sync` 提供 `wasi:filesystem`、`wasi:io`、`wasi:cli` 等实现；
- guest 内的 `.` 是宿主 cwd；绝对路径与 `..` 越界由 wasmtime 的路径解析拒绝，模块拿到 `NOT_PERMITTED`，自行转成 stderr + 非零退出码。

宿主 bindgen 仍然只针对 export-only 的 `shell-module` world；WASI 导入由 linker 提供，因此宿主契约里不出现 WASI 细节。WASI 版本必须与 wasmtime-wasi 对齐（当前 0.2.12），否则组件无法实例化。

重定向不改变契约：宿主按 `SimpleCommand.redirects` 打开文件，把 stdin/stdout/stderr 接好再调用模块。写文件要求目标挂载是 `:rw`，否则在调用模块前就以退出码 1 拒绝；路径先 canonicalize，再校验仍在挂载根内。

变量展开同样在宿主侧完成（`crate::expand`）：解析器保留原始 word，执行前用当前变量与上一条退出码展开 argv 和重定向目标。因此模块看到的始终是已展开的 `list<string>`，契约不需要新增字段。默认不向模块注入环境变量；`--env` 只影响 shell 侧展开。

## 调用时序

1. 宿主 `Linker` 就绪：`wasmtime_wasi::p2::add_to_linker_sync` 注册 WASI 实现；
2. `Store::new`，挂 `ShellState { WasiCtx, ResourceTable }`（cwd 以只读 preopen 注入）；
3. `ShellModule::instantiate` → 类型检查导出（组件可以 import WASI，linker 已有定义）；
4. `local_shell_command().call_exec(store, argv, stdin)`；
5. 读取 `CommandOutput`，写回管道/终端；
6. Store 丢弃，实例与文件句柄一起销毁。

每次调用都是新 Store：模块不能假设跨调用的内存状态会被保留。

## 扩展路线（按优先级）

| 能力 | 方案 | 阶段 | 状态 |
| --- | --- | --- | --- |
| stdin | `exec` 参数 `stdin: list<u8>` | 一 | **已实现（v0.2）** |
| 二进制输出 | `stdout`/`stderr` 改为 `list<u8>` | 一 | **已实现（v0.2）** |
| cwd | 加参数 `cwd: string`，或 world import 宿主函数 | 一 | 计划 |
| env | 加 `env: list<tuple<string,string>>` | 一 | 计划 |
| 文件系统 | WASI preopen + 能力清单 | 一/二 | **已实现（v0.3，只读 cwd）** |
| 流式输出 | WASI 0.3 `stream`/`future`，或分块 `write` 调用 | 三 | 待评估 |
| 取消 | 宿主 epoch/fuel 中断，或 WIT `cancel` | 三 | 待评估 |

每次扩展都要回答：**改 world 还是加参数？** 默认倾向加参数，world 结构保持稳定；破坏性变更必须走版本策略（见 [02](02-architecture.md#版本策略)）。

## 版本历史

| 版本 | 变更 | 影响 |
| --- | --- | --- |
| 0.1.0 | `command-output` 用 `string`，`exec` 只有一个参数 | 初版 |
| 0.2.0 | 增加 `stdin`；`stdout`/`stderr` 改为 `list<u8>` | 破坏性：所有模块必须重生成、重构建 |

## 兼容性检查清单

- [ ] WIT 改动后重跑 `scripts/build-module.*`，所有模块重新生成绑定；
- [ ] `wasm-tools component wit <组件>` 的输出与预期一致；
- [ ] `cargo test -p shell-core` 通过（组件缺失时会跳过，注意别被"跳过"骗了）；
- [ ] 更新本文语义表与版本历史；
- [ ] 若改变既有字段含义，升 WIT 版本并写迁移说明。

## 验证命令

```bash
wasm-tools component wit modules/cat/cat.component.wasm
cargo run -q -p shell-cli -- -c "echo hello | cat"
# hello
cargo run -q -p shell-cli -- -c "cat README.md"      # 读真实文件
cargo run -q -p shell-cli -- -c "cat ../outside.txt"  # permission denied, exit 1
cargo run -q -p shell-cli -- modules/cat/cat.component.wasm hello.txt
```