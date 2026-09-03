# Matching service · 设计

## 目标

提供一个可常驻运行的单品种撮合服务，使已通过风控的订单从 `exec.commands.<instrument>` 进入 `EngineRunner`，并将撮合结果发布到 `exec.events.<instrument>`。

## 边界与主题

服务只处理一个由 `ENGINE_INSTRUMENT` 配置的品种，默认 `BTCUSDT`。它使用既有 `NatsSubjects::for_instrument`，因此输入为 `exec.commands.<instrument>`、输出为 `exec.events.<instrument>`；该输入与 `RiskSubjects::for_instrument` 的已放行输出完全一致。服务不消费报价、不做风控，也不改变 JSON 命令或事件协议。

## 生命周期与可靠性

启动时，服务创建一个 `EngineRunner`，其有界队列容量来自 `ENGINE_QUEUE_CAPACITY`，默认 `1024`。该 runner 在服务生命周期内只创建一次；NATS 断连不会重置订单簿或队列状态。

服务以 `ENGINE_RECONNECT_DELAY_MS`（默认 `1000`）连接 NATS。连接失败、订阅结束或 adapter 返回错误时，服务等待该间隔后重连并以原 runner 再次运行 `NatsAdapter`。连接状态写入 stderr。重连期间 Core NATS 不提供持久投递保证；生产级消息持久化不属于本阶段。

## 错误与可观测性

无效命令、队列背压、runner 关闭及引擎错误由既有 `NatsAdapter` 编码为 `AdapterError` 并发布到 `exec.events.<instrument>`。服务持有一个 `NatsAdapterMetrics`，在重连之间累计；runner 自身指标仍可由其 `EngineHandle` 读取。此阶段日志至少包含连接成功、连接或 adapter 失败。

## 测试

进程级 NATS 集成测试验证两件事：

1. 对 `exec.commands.BTCUSDT` 的合法订单会生成对应 `exec.events.BTCUSDT` 事件。
2. 服务先于 NATS 启动时会持续重试；NATS 之后启动后，同一进程可以处理订单。

## 非目标

本阶段不实现多品种路由、JetStream、订单簿快照/恢复、HTTP 指标端点或跨进程 exactly-once 语义。
