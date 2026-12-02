# Caption: wasm-shell 剩余项收尾

- Task: 按既定目标收尾 wasm-shell 剩余内容：补作业控制/读取等 Bash 缺口，补 Windows 细节测试，并把过时的兼容性文档对齐到当前实现。
- Criteria:
  1. `fg`/`bg` 按兼容性文档返回可搜索的"不支持"文案与非零退出码，并有测试。
  2. `read -t`/`-s` 至少有一个明确行为（实现或显式报错），有测试。
  3. UNC 路径与 CRLF 行为有测试覆盖。
  4. `docs/05-compatibility.md` 与 `docs/09-roadmap.md` 不再声称已实现能力为"计划/不支持"。
  5. `cargo test -p shell-core` 与 `cargo test -p shell-cli` 全绿。
- Gate: `cargo test -p shell-core && cargo test -p shell-cli`
- Flow: A（代码），文档更新作为最后一步
- Approved: 用户指示"继续剩下内容"（2026-12-02），沿用既有目标

## Plan

- [x] 1. `fg`/`bg` 返回（entry 1）"job control is not supported"（退出码 2），新增负向测试。 | check: `cargo test -p shell-core --test negative`
- [x] 2. `read -t`/`-s` 明确行为并测试（entry 2）。 | check: `cargo test -p shell-core --test source_read`
- [x] 3. UNC 路径与 CRLF 行为测试（entry 3）。 | check: `cargo test -p shell-core --test windows_paths`
- [x] 4. 刷新 `05-compatibility.md` 与 `09-roadmap.md` 的过时声明（entry 4）。 | check: 文档自查 + 全量测试

## Entries
## 1. 作业控制内建的显式拒绝

- Saw: `fg`/`bg` 目前落到命令查找，返回 127 `command not found`，与兼容性文档约定的"可搜索的不支持文案"不符；`coproc` 由解析器返回 `this construct ... not supported`。
- Decided: 把 `fg`/`bg`/`suspend` 注册为内建，统一返回 `<name>: job control is not supported`，退出码 2；`coproc` 仍由解析器拒绝。
- Did: 在 dispatch 的内建分支处理三个名字，加入内建名表；新增 `tests/negative.rs`。
- Evidence: `cargo test -p shell-core --test negative` → `1 passed`。
- Outcome: done
## 2. read 的超时与静默选项

- Saw: `read` 只识别 `-r`/`-p`/`-n`；`-t`/`-s` 会被当成变量名，静默读入了错误目标。
- Decided: `-s` 在非交互输入下等价于无操作（本就没有回显）；`-t` 明确返回 `read: -t is not supported`、退出码 2，避免假装实现了超时。
- Did: 在参数解析中分开处理两个选项，新增两条用例。
- Evidence: `cargo test -p shell-core --test source_read` → `2 passed`。
- Outcome: done
## 3. UNC 与 CRLF 回归测试

- Saw: 现有 `windows_paths.rs` 只覆盖超长路径；UNC 与 CRLF 没有用例，兼容性文档却已声称支持。
- Decided: 用两个回归用例固定现状，不新增实现。
- Did: `unc_guest_path_is_rejected` 断言 `ls //server/share` 非零且含 permission denied；`crlf_script_runs_without_trailing_carriage_returns` 断言 CRLF 脚本输出恰好 `one\ntwo\n`。
- Evidence: `cargo test -p shell-core --test windows_paths` → `3 passed`。
- Outcome: done
## 4. 兼容性文档与路线图对齐实现

- Saw: `05-compatibility.md` 仍称重定向/列表/展开在解析期返回 Unsupported、`|&` 被拒绝、`local` 未做、数组与算术"待定"；`09-roadmap.md` 仍写 93 个测试、REPL/Windows 平台 ⬜。
- Decided: 只改与当前实现矛盾的句子和状态，不重写文档；用脚本探针逐项核对改动后的声明。
- Did: 更新执行器概述、管道/变量/函数/算术/数组/trap/作业控制/内置命令各行；新增 `read` 选项行；路线图加 2026-12-02 现状并改状态表。
- Evidence: 探针脚本输出 `arith=14`、`array=b/3`、`default=fallback`、`local=inner/after=outer`、`readt=2`；全量门禁 `cargo test -p shell-core` 无失败、`cargo test -p shell-cli` → 6 passed。
- Outcome: done
