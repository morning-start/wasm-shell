# Shell 命令契约

> 状态：草案 v0.1 · 适用阶段：一 · 契约真源：[wit/shell.wit](../wit/shell.wit)

## 现状

```wit
package local:shell@0.1.0;

interface command {
    record command-output {
        stdout: string,
        stderr: string,
        exit-code: u32,
    }
    exec: func(args: list<string>) -> result<command-output, string>;
}

world shell-module {
    export command;
}
```

任何导出 `local:shell/command` 的组件，都是一个可被调度的命令。当前实现：`cat`、`echo`（注册表按 `modules/<name>/<name>.component.wasm` 发现）。

## 语义约定（v0.1）

| 项 | 约定 |
| --- | --- |
| `args` | 完整 argv，`argv[0]` 是程序名；宿主按组件文件名补上（`cat.component.wasm` → `cat`） |
| 编码 | 组件边界是 UTF-8；MoonBit 侧 UTF-16 由 `wasm-tools component embed --encoding utf16` 转码，模块作者不需要手工转换 |
| `stdout`/`stderr` | 当前是完整字符串，一次性返回；**二进制输出不支持**，这是已知限制 |
| `exit-code` | WIT 是 `u32`；宿主映射到 Shell 的 0–255，超过 255 按 255 处理 |
| `Ok(output)` | 命令正常执行完毕（退出码可非零，如 `grep` 未匹配） |
| `Err(message)` | 模块**无法产出结果**的异常（参数非法、内部错误）；宿主映射为退出码 70 并把 message 写 stderr。**不要用 Err 表达"命令失败"**，那属于 `exit-code` |

区分 `Err` 与 `exit-code` 是硬约定：前者是"模块坏了/调用错了"，后者是"命令跑了，结果如此"。混用会让管道、`if`、`&&` 的语义失真。

## 调用时序

1. 宿主 `Linker` 就绪（当前世界无 import，空 Linker 即可）；
2. `Store::new`，挂 `ShellState`（未来放 cwd/env/stdio 能力）；
3. `ShellModule::instantiate` → 类型检查导出；
4. `local_shell_command().call_exec(store, argv)`；
5. 读取 `CommandOutput`，写回管道/终端；
6. Store 丢弃，实例销毁。

每次调用都是新 Store：模块不能假设跨调用的内存状态会被保留。

## 扩展路线（按优先级）

| 能力 | 方案候选 | 阶段 | 备注 |
| --- | --- | --- | --- |
| stdin | WIT 参数加 `stdin: list<u8>` 或独立 `stdin` 接口 | 一 | 管道需要；二进制安全优先 `list<u8>`，文本在宿主侧解码 |
| cwd | 加参数 `cwd: string`，或 world import 宿主函数 | 一 | 参数更简单，但每次调用都传 |
| env | 加 `env: list<tuple<string,string>>` | 一 | 只传显式声明的变量，避免整块环境泄漏 |
| 文件系统 | WASI preopen + 能力清单 | 二 | 模块不自己拼路径逃逸；preopen 白名单由宿主给 |
| 流式输出 | WASI 0.3 `stream`/`future`，或分块 `write` 调用 | 三 | 现在的一次性字符串会占内存，长输出需要流 |
| 取消 | 宿主 epoch/fuel 中断，或 WIT `cancel` | 三 | 对应 TaskScope 的协作式取消 |

每次扩展都要回答：**改 world 还是加参数？** 默认倾向加参数，world 结构保持稳定；破坏性变更必须走版本策略（见 [02](02-architecture.md#版本策略)）。

## 兼容性检查清单

- [ ] WIT 改动后重跑 `scripts/build-module.*`，所有模块重新生成绑定；
- [ ] `wasm-tools component wit <组件>` 的输出与预期一致；
- [ ] `cargo test -p shell-core` 通过（组件缺失时会跳过，注意别被"跳过"骗了）；
- [ ] 更新本文与 [03 的语义表](#语义约定v01)；
- [ ] 若改变既有字段含义，升 WIT 版本并写迁移说明。

## 验证命令

```bash
wasm-tools component wit modules/cat/cat.component.wasm
cargo run -q -p shell-cli -- modules/cat/cat.component.wasm hello.txt
# cat (wasm) received 2 args
```
