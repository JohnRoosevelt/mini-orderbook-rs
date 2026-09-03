# matching-engine-rs · 第一版设计

## 目标与边界

第一版是单 instrument、单线程的确定性撮合引擎。它消费有序命令并产生有序事件；同一命令序列必须得到完全相同的事件序列和最终订单簿状态。

不包含 Tokio、网络、NATS、持久化服务、风控或多交易对调度。这些都放在核心确定性被证明之后。

## 模块与依赖

`matching-engine-rs` 是独立 Cargo crate，通过本地 path dependency 复用 `../mini-orderbook-rs`。`mini-orderbook` 仍只负责订单簿状态转换；新 crate 负责协议化命令、顺序、事件与回放。

## 数据流

```text
Vec<SequencedCommand> -> Engine::process -> Vec<SequencedEvent>
                                  |                 |
                                  v                 v
                             OrderBook          Engine journal
```

- `SequencedCommand`：严格单调递增的 `sequence` 加 `Submit(Order)` 或 `Cancel { client_order_id }`。
- `Engine`：保存 `instrument_id`、下一个期望 sequence、`OrderBook` 和只追加事件 journal。
- `SequencedEvent`：每个命令至少产生一个结果事件；成交拆为逐笔 `Trade`，随后跟 `OrderUpdate` 或 `Rejected`。事件携带触发命令的 sequence。
- `replay`：在新的 Engine 上依序处理原命令，将事件向量与最终顶层盘口/状态进行比对。

## 顺序与错误语义

命令 sequence 必须等于引擎期望值；重复、跳号和倒序均返回 `EngineError::SequenceMismatch`，并且不改变订单簿、期望 sequence 或 journal。

提交后由订单簿拒绝的订单会形成业务 `Rejected` 事件，而非引擎错误；撤销不存在或终态订单形成 `CancelRejected` 事件。成功撤单形成 `Canceled` 事件。

## 测试验收

1. 有序 submit/cancel 命令生成可预期事件，并维护最优买卖价。
2. 非连续 sequence 被拒绝且状态不变。
3. 同一命令 journal 在新引擎重放，事件序列与最终快照相同。
4. `cargo fmt --check`、`cargo test --all-targets` 和 `cargo clippy --all-targets -- -D warnings` 均通过。

## 后续阶段

第二阶段将同步 `process` 包入 Tokio 单消费者循环；第三阶段由 NATS adapter 将外部消息转换为命令，并发布事件。核心协议和回放测试保持不变。
