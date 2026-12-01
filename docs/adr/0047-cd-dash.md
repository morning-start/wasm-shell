# ADR 0047: `cd -` and PWD/OLDPWD

## 状态

接受（main）

## 决策

- 每次成功 `cd` 后设置 `PWD` 与新 `OLDPWD`；
- `cd -` 切回 `OLDPWD` 并输出新路径；
- `OLDPWD` 未设置时返回 1；
- 仍通过 sandbox `with_cwd` 校验不越界。

## 限制

- `PWD`/`OLDPWD` 初始为空（启动时不自动设置）；
- `cd` 无参数使用 `HOME`，未设置时回 `/`；
- 支持 `cd ~` 与 `cd ~/sub` 的简单 HOME 展开。