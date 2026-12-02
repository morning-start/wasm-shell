# ADR 0063: CI 分两个 job，模块是测试前置条件

## 状态

接受（main）

## 背景

给 CI 做验收时发现一个真问题：`echo`、`cat`、`ls`、`grep` 都是 **wasm 模块**，
不是 shell 内建（内建只有 `true`/`false`/`test`/`cd`/`pwd`/`export`/`printf` 等）。
而 `modules/*/*.component.wasm` 被 `.gitignore` 排除，所以全新 checkout **没有任何模块**。

原来的 CI 只有 `cargo test -p shell-core` 一步，在没有模块的 runner 上必然大面积失败。

## 试过但否决

**让所有依赖模块的测试在缺模块时静默跳过。** 实测这么做会让 CI 显示绿色，
但实际只跑了少量内建命令测试——**假绿比红灯更危险**。而且 `echo` 缺失时连管道都跑不了，
所谓「无模块的测试」几乎没有覆盖价值。已回退。

## 决策

CI 拆成两个 job：

1. **`test-no-modules`（ubuntu，无 MoonBit）**：只跑确定不依赖 wasm 阶段的套件
   （`dispatch`/`cwd`/`glob`），加上 `cargo fmt` 与 release 构建。
   **本地实测：4 + 9 + 6 = 19 个测试通过**（把 `modules/` 改名后跑出来的）。
2. **`test-with-modules`（windows，装 MoonBit + wasm-tools）**：`scripts/build-all.ps1`
   构建四个模块，然后跑全量 `cargo test -p shell-core -- --test-threads=1`。

## 相关产品改动

`Registry::discover` 现在**容忍模块目录缺失**：没有模块目录时 shell 仍能启动并运行内建命令，
只是 wasm 命令报 `command not found`。此前会直接构造失败。

实测：把 `modules/` 改名后 `shell-cli -c "pwd"` 正常，`echo` 报 `command not found`，
退出码正常。这是合理语义——模块是可选的，内建不是。

## 未验证

CI 的两个 job **没有在真实 GitHub runner 上跑过**（本机无法访问 Actions）。
两段流程都在本地用等价命令验证过：

- 无模块子集：改名 `modules/` 后 `cargo test --test dispatch --test cwd --test glob` 全绿；
- 有模块全量：`cargo test -p shell-core -- --test-threads=1` 全绿；
- `scripts/build-all.ps1` 通过 PowerShell 语法解析检查。

## 新增文件

- `scripts/build-all.ps1` / `scripts/build-all.sh`：一次性构建全部模块；
- `.github/workflows/ci.yml`：重写为双 job。
