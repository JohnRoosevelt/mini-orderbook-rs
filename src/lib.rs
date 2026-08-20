//! mini-orderbook-rs —— 极简限价订单簿，Rust 交易撮合练习项目。
//!
//! 目标：用最小的代码量演示真实撮合引擎的核心机制：
//! - price-time priority（价格优先、时间优先）
//! - limit / market 订单
//! - 撤单、best bid/ask、spread、depth
//!
//! 学习路线（README 里有扩展 TODO）：
//! 1. 先读懂本 crate，能向别人讲清每个数据结构为什么这么选；
//! 2. 加 IOC/FOK 订单类型；
//! 3. 用 criterion 做基准；
//! 4. 第 2 个月把它升级成事件驱动撮合引擎（matching-engine-rs）。

pub mod instrument;
pub mod orderbook;
pub mod types;

pub use instrument::Instrument;
pub use orderbook::OrderBook;
pub use types::{
    Fill, Order, OrderStatus, OrderType, Price, Quantity, Reject, Side, TimeInForce, TimestampNs,
};
