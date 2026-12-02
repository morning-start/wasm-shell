# ADR 0051: Pipeline stdin from a feeder thread

## 状态

接受（main）

## 决策

- 原生 pipeline 的 stdin 由独立线程写入第一个 child；
- 主线程只负责等待最后一个 child 与其它 child；
- 中断时先 kill 再 join feeder，避免写阻塞。

## 原因

父进程同步写 stdin 时，若第一级已经写满管道缓冲（Windows 约 64 KiB）
而自己不读，双方会互相等待。改成后台线程写即可解除。

## 限制

- 仍未做中间级的异步泵（中间级仍按 child 间直接 pipe，不经过父进程）；
- feeder 线程在中断时依靠管道关闭退出，不做强制取消。
