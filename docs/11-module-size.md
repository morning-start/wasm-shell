# 模块体积基线

> 测量日期 2026-12-02 · `cargo test -p shell-core --test size_budget -- --nocapture`

## 当前体积

| 模块 | 体积 | 预算 | 说明 |
| --- | --- | --- | --- |
| `echo` | 12,123 B | 16 KB | 纯函数，无 WASI |
| `cat` | 22,323 B | 28 KB | WASI filesystem |
| `ls` | 30,447 B | 40 KB | WASI filesystem + 排版 |
| `grep` | 206,778 B | 240 KB | 含完整 regexp 引擎 |
| 合计 | 271,671 B | — | 4 个模块 |

## grep 为什么这么大

`grep` 依赖 `moonbitlang/regexp@0.3.7`，其中 **Unicode 表占了 data 段 114 KB**：

```text
       code   | 87,123 bytes | 401 funcs   ← 逻辑
       data   | 114,112 bytes | 1 segment  ← Unicode 表
```

单段 114 KB 的常量数据无法通过 strip 或优化去掉——它就是正则引擎的字典。
`grep` 是 `echo` 的 **17.1 倍**，差值约 190 KB，基本都来自这个依赖。

## 试过但无效

- `moon build --strip`：release 产物本来就不带调试信息，体积**一个字节没变**（已回滚）。
- `wasm-tools strip`：206,778 → 205,379 B，只省 1.4 KB，且 strip 掉的是 name 段，
  对排障有害，收益不成比例，未采纳。

## 若要进一步减小（未实施）

1. **正则子集自实现**：`grep` 只需要字面量、`.`、`*`、`[]`、`^`、`$`，不需要完整
   Unicode 类别与回溯引擎。自写一个 ~5 KB 的子集匹配器可把 grep 压到 30 KB 量级，
   代价是方言更窄（当前文档已经把方言列为「非 POSIX」）。
2. **拆成两个模块**：`grep`（字面量/-F）与 `grep -E`（正则），按需加载。

两条都要改方言承诺，属于产品决策，不只是优化。

## 如何复现

```bash
cargo test -p shell-core --test size_budget -- --nocapture
```

预算超限即失败，防止体积悄悄膨胀；合理增长时在同一提交里调高预算并说明原因。
