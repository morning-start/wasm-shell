# ADR 0058: install 强制 digest 校验

## 状态

接受（main）

## 背景

文档 04 承诺「拉取走 OCI，digest 校验失败必须拒绝加载」。本项目没有 HTTP/TLS 依赖，
也不该为了一个安装路径把它们引进来。但**校验**才是安全要点，拉取只是传输。

## 决策

- 拆成两步：**传输**由外部完成（`curl`/`oras`/手工拷贝），**安装**由 `wasm-shell install` 完成；
- `install <source> --name <n> --digest sha256:<hex>`：
  - 无 `--digest` 直接拒绝（不可安装未固定 digest 的组件）；
  - digest 不匹配 → 拒绝，且**不落盘**；
  - 匹配后还要能被引擎加载，否则同样拒绝（digest 对但产物坏仍然坏）；
  - 名字含 `/`、`\\`、`..` 一律拒绝，防止写出模块目录；
- 库侧 `install_component` 是同一实现，供测试和其它宿主复用。

## 限制

- 没有内建 OCI 拉取；
- 未校验 sidecar；安装后仍需模块自带 `capabilities.json`（缺失则收窄为空权限）；
- 没有签名，digest 来源仍需可信渠道。
