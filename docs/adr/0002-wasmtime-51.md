# ADR-0002: 宿主固定 Wasmtime 51，而非蓝图中的 22

- 状态：生效
- 日期：2026-11-28
- 相关：docs/

## 背景

初始蓝图写 `wasmtime = "22"`。22 发布于 2024 年；当前（2026-11）稳定版为 51.0.0。两者的组件 API 与错误类型不同。

## 决策

- 使用 `wasmtime = "51.0.0"`，不启用额外 feature（组件模型默认开启）；
- `Config::wasm_component_model(true)` 仍显式设置，集中在 `shell_core::engine()`；
- 每季度复核一次升级；升级前跑端到端测试与 `wasm-tools component wit` 对比。

## 理由

- 新项目不应从两年前的运行时起步；
- 51 的 `instantiate` 直接返回 world 结构体，代码更简单；
- 实际踩到的差异：`wasmtime::Error` 不实现 `std::error::Error`，不能直接套 `anyhow::Context`，需 `map_err` 转字符串。

## 后果

- 与网上大量基于 22 的示例代码不兼容，遇到报错先看当前 API；
- 运行时版本锁定在 Cargo.lock，CI 与发布必须用它；
- 升级可能带来性能/体积变化，需重新记录基线。

## 替代方案

- 保持 22：示例多，但已过时且修复不再来，否决。
- 跟随最新 rc：不稳定，否决。

