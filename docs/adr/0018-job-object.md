# ADR 0018: Job Object kill-on-close

## 状态

接受（main，Windows）

## 决策

- 每个 `Registry` 创建一个 Windows Job Object；
- 设置 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`、`JOB_OBJECT_LIMIT_ACTIVE_PROCESS`、`JOB_OBJECT_LIMIT_PROCESS_MEMORY`、`JOB_OBJECT_LIMIT_JOB_MEMORY`；
- 限制：单进程 512 MiB、Job 总内存 1 GiB、最多 64 个活跃进程、CPU 硬上限 50%；
- 所有原生命令 child（前台、后台、原生 pipeline 各阶段）spawn 后立即 `AssignProcessToJobObject`；
- `Registry` drop 时关闭 job handle，未退出的 child 被终止。

## 验证

- `tests/job_object.rs` 查询并断言 64 进程上限、内存上限，再启动后台 `ping` + 延迟写文件，drop registry 后等待 6 秒，标记文件不存在。

## 限制

- CPU 限额是硬编码 50%，尚未可配置；
- 内存/进程数/CPU 上限默认硬编码，可用 `Registry::with_job_limits` 重配；
- CLI 支持 `--job-memory-mb`、`--job-processes`、`--job-cpu-percent`。
- 没有受限令牌/AppContainer；
- 嵌套 Job 依赖 Windows 8+；
- 非 Windows 无此机制。