# 性能基线

> 测量环境：Windows 11 / release=false（`cargo test`，debug 构建）· 日期 2026-12-02
>
> 数字是**中位数**，来自 `cargo test -p shell-core --test perf -- --nocapture`。
> debug 构建会比 release 慢，这里只用于**相对比较与回归观察**，不是对外承诺。

## 结果

| 项目 | 耗时（中位数） | 说明 |
| --- | --- | --- |
| `engine()` 创建 | 0.02 ms | Wasmtime 引擎本身很便宜 |
| `Registry::discover`（4 模块） | 0.34 ms | 只扫目录 + 记录路径，不加载组件 |
| 内建命令（`true`） | 81 µs | 纯宿主逻辑的基准线 |
| 原生命令（`cmd /C ver`） | 28.3 ms | 主要是进程创建 |
| wasm 模块（`echo`） | 31.9 ms | 每次调用新建 Store + 实例化 + WASI ctx |

## 观察

1. **wasm 每命令 32 ms 是当前最大的开销**，比内建高约 400 倍，与原生命令同量级。
   这与「Wasm 调用有固定开销」的预期一致，但绝对值偏高，值得优化。
2. 引擎与注册表都很便宜，说明开销集中在**每次调用的 Store 创建 + 实例化 + WASI preopen**。
3. 原生命令 28 ms 基本是 OS 进程创建成本，不是本项目能优化的部分。

## 已知的优化方向（未实施）

- **复用 Store**：当前每个命令一个独立 Store（安全边界），若改为「每会话一个 Store + 重置 WASI ctx」，
  可省掉实例化；代价是模块间内存不再隔离，需要重新论证。
- **预计算 preopen 路径**：`wasi_ctx` 每次对挂载做 canonicalize；挂载在会话内基本不变，可缓存。
- **release 构建测量**：当前是 debug 数据，release 下的绝对值需要单独测。

## 如何复现

```bash
cargo test -p shell-core --test perf -- --nocapture
```

测试只对「不能让内建比 wasm 还慢」这类荒谬回归做断言，其余数字仅供观察。
