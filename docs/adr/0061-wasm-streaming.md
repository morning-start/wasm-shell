# ADR 0061: wasm 段不流式，WASI 0.3 暂不绑定（决策点 G3）

## 状态

接受（main）· 对应路线图决策点 G3

## 问题

阶段三原本计划做「wasm 段流式 I/O」。实测后结论是：**这不是宿主能优化的，是契约形状决定的。**

## 证据

1. `wit/shell.wit` 的契约是：
   ```wit
   exec: func(args: list<string>, stdin: list<u8>) -> result<command-output, string>;
   ```
   stdin 是一整块字节进，stdout/stderr 是一整块字节出。**没有任何回调、reader 或分块接口**，
   宿主在 `exec` 返回前看不到任何输出。
2. `tests/wasm_stream_api.rs` 固化了这一点：一次调用只拿到一个完整 `CommandOutput`。
3. 因此「wasm 级之间流式」= 改契约；改契约 = 所有模块（当前 4 个 MoonBit 模块）重新生成绑定并重写实现。

## WASI 0.3 能否解决

wasmtime 51 的 `wasmtime-wasi` **确实**提供了 `p3` feature：

```toml
p3 = ["wasmtime/component-model-async", "wasmtime/component-model-bytes"]
```

也就是说 async 组件模型与 bytes 原语在依赖里已可用。理论上可以把契约改成
`stream<u8>` 形式，让模块边读边写。

## 决策

**暂不绑定 WASI 0.3，也不改契约。** 理由：

1. 当前 `exec` 的整块语义对**管道内的 wasm 级**是正确的：`echo`/`cat`/`grep` 都是
   短输入短输出，缓冲不是瓶颈；实测每命令 1.9 ms，远低于原生命令 28 ms。
2. 真正需要流式的是**大文件**与**长驻输出**场景，而这两类目前由原生命令承担，
   原生层已经是真流式（ADR-0051）。
3. 改契约的收益目前 < 成本：4 个模块重写 + 绑定重生成 + 语义重新论证（背压、取消、错误传播）。
4. `p3` 在 wasmtime 中仍标为需要显式开启的实验特性；绑上去等于把项目绑到未定型的接口上。

## 何时重新评估

- 出现「wasm 模块必须处理超过几十 MB 输入」的真实需求；
- 或 `p3` 在 wasmtime 中转为默认、且 MoonBit 侧有稳定的 async 组件支持；
- 或某个模块用例明确需要「边算边出」（如流式 `tail -f`、实时过滤）。

## 已保留的能力

- **原生段之间**是真 OS pipe（ADR-0051）；
- **混合管道最后一级**原生命令直通终端（ADR-0050）；
- **CLI 单条/整条原生 pipeline** 直接继承终端，重定向直接写文件（ADR-0029）。

也就是说：需要流式的地方已经流式了，wasm 级是唯一仍缓冲的部分，而它恰好不需要缓冲优化。
