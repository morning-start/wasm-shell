# ADR-0001: WIT 契约放仓库根目录，作为唯一真源

- 状态：生效
- 日期：2026-11-28
- 相关：docs/

## 背景

宿主（Rust）与模块（MoonBit/Rust）必须从同一份 WIT 生成绑定。若每个 crate 各存一份，版本漂移会直接表现为组件链接/实例化失败，而且难以定位。

## 决策

- 仓库根 `wit/` 是唯一真源；
- 宿主编译期用 `wasmtime::component::bindgen!({ path: "../../wit/shell.wit" })` 读它；
- 模块侧由构建脚本把根 WIT 复制进 `modules/<name>/wit/`（构建输入，已 gitignore），再用 `wit-bindgen moonbit` 生成；
- 契约版本写在 WIT package 里（当前 `local:shell@0.1.0`），world 名稳定。

## 理由

- 单一真源让"改契约"只有一个入口；
- 宿主编译失败即时暴露不兼容；
- 模块侧复制而非符号链接，避免 Windows 上链接权限/大小写问题。

## 后果

- 改 WIT 必须重跑所有模块的构建脚本；
- `modules/*/wit/` 不入库，新模块必须先构建再检查接口；
- 命名空间 `local` 是占位，发布前需改名并升版本。

## 替代方案

- 各 crate 自带 WIT：漂移风险高，否决。
- 独立 `wit-contract` crate 生成：多一层，但宿主已能直接 bindgen，收益不足；若出现第三种宿主语言再考虑。

