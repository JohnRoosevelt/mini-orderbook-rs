# Tokio runner · 设计

## 目标

在不改变同步 `Engine` 或其确定性回放语义的前提下，提供一个 Tokio 单消费者运行层。多个异步调用方可提交命令；唯一 worker 按 channel 接收顺序调用 `Engine::process`。

## 边界

本阶段不接 NATS、网络、持久化、风控或多 instrument 分片。队列容量由调用方在启动时指定，默认示例使用 1024。

## API

`EngineRunner::spawn(engine, capacity)` 返回
`Result<(EngineHandle, JoinHandle<Engine>), RunnerConfigError>`；容量为 `0` 时返回
`RunnerConfigError::ZeroCapacity`，不启动任务也不触发 panic。

- `EngineHandle::try_submit(command)` 使用 `mpsc::Sender::try_send`，立即返回一个 `oneshot::Receiver` 或 `SubmitError::{Backpressure, Closed}`。
- 成功入队后，调用方 await 该 receiver，获得同步 `Engine::process` 的 `Result<Vec<SequencedEvent>, EngineError>`。
- 所有 `EngineHandle` 被 drop 后，worker 排空已入队命令并退出，`JoinHandle` 返回最终 `Engine`。

## 顺序与错误

只有 worker 持有可变 `Engine`，因此 sequence 检查、journal 和订单簿变更继续在线性顺序中执行。队列满时请求从未入队；关闭时请求也从未入队。调用方放弃接收结果不会影响命令处理。

## 验收

1. 两个连续命令经 handle 处理后，结果和同步 Engine 一致。
2. 容量为 1 且 worker 未开始消费时，第二次 `try_submit` 返回 `Backpressure`。
3. 所有 handle drop 后 worker 退出，并返回包含已处理命令的 Engine。
4. `cargo fmt --check`、`cargo test --all-targets`、`cargo clippy --all-targets -- -D warnings` 通过。
