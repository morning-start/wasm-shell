# Shell 命令契约

> 状态：草案 v0.2 · 适用阶段：一 · 契约真源：[wit/shell.wit](../wit/shell.wit)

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
```

任何导出 `local:shell/command` 的组件，都是一个可被调度的命令。当前实现：`cat`、`echo`（注册表按 `modules/<name>/<name>.component.wasm` 发现）。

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

## 调用时序

1. 宿主 `Linker` 就绪（当前世界无 import，空 Linker 即可）；
2. `Store::new`，挂 `ShellState`（未来放 cwd/env/stdio 能力）；
3. `ShellModule::instantiate` → 类型检查导出；
4. `local_shell_command().call_exec(store, argv, stdin)`；
5. 读取 `CommandOutput`，写回管道/终端；
6. Store 丢弃，实例销毁。

每次调用都是新 Store：模块不能假设跨调用的内存状态会被保留。

## 扩展路线（按优先级）

| 能力 | 方案 | 阶段 | 状态 |
| --- | --- | --- | --- |
| stdin | `exec` 参数 `stdin: list<u8>` | 一 | **已实现（v0.2）** |
| 二进制输出 | `stdout`/`stderr` 改为 `list<u8>` | 一 | **已实现（v0.2）** |
| cwd | 加参数 `cwd: string`，或 world import 宿主函数 | 一 | 计划 |
| env | 加 `env: list<tuple<string,string>>` | 一 | 计划 |
| 文件系统 | WASI preopen + 能力清单 | 一/二 | 下一步 |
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
cargo run -q -p shell-cli -- modules/cat/cat.component.wasm hello.txt
# cat (wasm) received 2 args
```
