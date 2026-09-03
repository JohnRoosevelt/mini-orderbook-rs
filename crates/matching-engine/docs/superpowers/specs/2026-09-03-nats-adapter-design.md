# NATS pub/sub adapter · 设计

## 目标

将 JSON 编码的订单命令从 NATS subject 转为 `EngineHandle` 请求，并把每个处理结果发布为 JSON 事件。撮合、顺序、背压和回放仍由已有 Engine/runner 负责。

## Subjects 与 JSON 协议

对于 instrument `BTCUSDT`：

- 输入：`exec.commands.BTCUSDT`
- 输出：`exec.events.BTCUSDT`

输入 `CommandEnvelope` 含 `sequence` 和 tagged JSON `command`；输出 `EventEnvelope` 含相同 `sequence` 与 tagged JSON `event`。价格和数量沿用整数 tick 单位；JSON 中使用 `u64`，不传浮点。

## Adapter

`NatsAdapter::run(client, handle, subjects, metrics)` 订阅 command subject 并循环处理消息：解码成功时调用 `try_submit`；收到引擎结果后逐条发布事件。JSON 解码失败、队列满、runner 关闭或 reply channel 关闭时，adapter 发布一个 `AdapterError` event，且绝不将无效命令送入引擎。`NatsAdapterMetrics` 提供接收、解码错误、runner 失败、引擎错误、回复丢失和已发布事件的只读累计快照。

## 边界与可靠性

本阶段使用 core NATS at-most-once pub/sub，不做 JetStream ack、重投或去重。网络连接/订阅/发布失败使 `run` 返回错误，由进程监督层重启；不会伪造已处理结果。

## 测试

1. JSON round-trip 保留 sequence、订单字段、成交和错误字段。
2. 纯函数解码拒绝非法 JSON，且没有 Engine 副作用。
3. 集成测试在本机 `nats-server` 可用时验证 command subject 到 event subject 的完整链路；当前环境没有可连接的 NATS server，故该测试将标记 ignored，并给出启动命令。
