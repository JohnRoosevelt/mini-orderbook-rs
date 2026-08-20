//! 订单簿数据结构 + 只读查询（best/spread/depth/status）。
//! 写操作（submit/cancel/matching）在子模块 `matching`：
//! 同模块树内可访问私有字段，对外仍是 `OrderBook` 一个入口类型。

pub(crate) mod matching;

use std::collections::{BTreeMap, HashMap};

use crate::types::{OrderStatus, Price, Quantity, Side};

/// 簿中一笔挂单的内部表示：side/price 不存这里——
/// 它们分别由所在 BookSide 和价位 key 表达，避免冗余和不一致。
pub(crate) struct RestingOrder {
    /// 客户订单号，与 `orders` 台账关联。
    pub(crate) id: u64,
    /// 剩余未成交量，撮合时扣减，减到 0 出队。
    pub(crate) qty: Quantity,
}

/// 一个价位：同价订单按到达顺序排队（price-time priority 的"时间优先"）。
pub(crate) struct PriceLevel {
    /// 同价订单队列，队首→队尾 = 到达先后，撮合从队首吃起（FIFO）。
    pub(crate) queue: std::collections::VecDeque<RestingOrder>,
    /// 该价位剩余量聚合缓存 = queue 内各订单 qty 之和。
    /// 目的：depth/best 等查询不必每次扫队列求和；
    /// 代价：凡改簿（submit/撮合/cancel）必须同步它，不变量靠测试钉住。
    pub(crate) live_qty: Quantity,
}

impl PriceLevel {
    pub(crate) fn new() -> Self {
        Self {
            queue: std::collections::VecDeque::new(),
            live_qty: Quantity::new(0),
        }
    }
}

/// 单侧（买簿或卖簿）的全部价位。
pub(crate) struct BookSide {
    /// key = 价格（BTreeMap 升序即"价格优先"），value = 该价位队列。
    /// 选 BTreeMap 是为了有序：极值（best bid/ask）、有序迭代（depth）、
    /// 范围查询（撮合）都是 O(log n) 级；代价是点查常数大于 HashMap。
    pub(crate) levels: BTreeMap<Price, PriceLevel>,
}

impl BookSide {
    pub(crate) fn new() -> Self {
        Self {
            levels: BTreeMap::new(),
        }
    }
}

/// 订单内部生命周期台账（状态机），与对外标签 OrderStatus 是两层：
/// - Resting：在簿上等待撮合，携带"在哪侧 + 剩余量"——撤单与撮合各自需要的数据；
/// - Terminal：Filled/Canceled/Rejected，进入后没有出口。
/// 用枚举让"已成交却还有剩余量"这类非法组合无法被表示。
pub(crate) enum OrderState {
    Resting { side: Side, remaining: Quantity },
    Terminal(OrderStatus),
}

/// 整个订单簿 = 两侧簿 + 一张全局订单台账。
pub struct OrderBook {
    /// 买簿（bids）：最优 = 最高价（升序的最大键）。
    pub(crate) bids: BookSide,
    /// 卖簿（asks）：最优 = 最低价（升序的最小键）。
    pub(crate) asks: BookSide,
    /// 订单号 → 状态台账：撤单/查询 O(1)。
    /// 注意数据双份存放（这里 + 价位队列），同步靠代码纪律、不变量靠测试钉住。
    pub(crate) orders: HashMap<u64, OrderState>,
}

impl Default for OrderBook {
    fn default() -> Self {
        Self::new()
    }
}

impl OrderBook {
    pub fn new() -> Self {
        Self {
            bids: BookSide::new(),
            asks: BookSide::new(),
            orders: HashMap::new(),
        }
    }

    pub fn best_bid(&self) -> Option<Price> {
        // 买簿升序，最优买价 = 最大键
        self.bids.levels.last_key_value().map(|(p, _)| *p)
    }

    pub fn best_ask(&self) -> Option<Price> {
        // 卖簿升序，最优卖价 = 最小键
        self.asks.levels.first_key_value().map(|(p, _)| *p)
    }

    pub fn spread(&self) -> Option<Price> {
        match (self.best_bid(), self.best_ask()) {
            (Some(b), Some(a)) => Some(Price::new(a.get().saturating_sub(b.get()))),
            _ => None,
        }
    }

    /// 各价位 (price, live_qty)，买侧从最优价往下、卖侧从最优价往上。
    pub fn depth(&self, side: Side) -> Vec<(Price, Quantity)> {
        let book = match side {
            Side::Buy => &self.bids,
            Side::Sell => &self.asks,
        };
        let it = book
            .levels
            .iter()
            .filter(|(_, l)| l.live_qty.get() > 0)
            .map(|(p, l)| (*p, l.live_qty));
        match side {
            Side::Buy => it.rev().collect(),
            Side::Sell => it.collect(),
        }
    }

    pub fn status(&self, client_order_id: u64) -> Option<OrderStatus> {
        match self.orders.get(&client_order_id) {
            Some(OrderState::Resting { remaining, .. }) => Some(if remaining.get() > 0 {
                OrderStatus::Accepted
            } else {
                OrderStatus::Filled
            }),
            Some(OrderState::Terminal(s)) => Some(*s),
            None => None,
        }
    }

    /// 提交订单：订单生命周期入口，委托 matching 子模块（保持对外 API 形状不变）。
    pub fn submit(
        &mut self,
        order: crate::types::Order,
    ) -> (Vec<crate::types::Fill>, Option<crate::types::Reject>) {
        matching::submit(self, order)
    }

    /// 撤单：仅对仍挂在簿上的订单有效，委托 matching 子模块。
    pub fn cancel(&mut self, client_order_id: u64) -> bool {
        matching::cancel(self, client_order_id)
    }
}
