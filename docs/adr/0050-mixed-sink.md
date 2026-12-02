# ADR 0050: Mixed pipeline streaming sink

## 状态

接受（main）

## 决策

- 多级 pipeline 的最后一级若是原生命令，其 stdout 直接继承终端；
- 前面各级的输出仍按现有方式喂给下一级；
- 单命令 pipeline 不走该路径（调用方仍需收集 stdout）；
- 执行前检查中断标志，命中返回 130。

## 限制

- 只有最后一级受益，中间级仍缓冲；
- 最后一级不能带重定向；
- 混合 wasm 级仍缓冲。
