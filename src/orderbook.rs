//! 限价订单簿核心：BTreeMap 维护价格优先，VecDeque 维护时间优先。

use std::collections::{BTreeMap, HashMap, VecDeque};

/// 价格：以最小 tick 为单位的整数，newtype 包装。
///
/// 为什么是 newtype 而不是 `type Price = u64`：
/// 别名对编译器完全透明，参数传反了（数量当价格）不会报错；
/// newtype 是独立类型，单位混传直接编译失败——
/// 毫秒当纳秒、数量当价格，是真实交易系统的经典事故来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Price(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quantity(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimestampNs(u64);

impl Price {
    pub const fn new(v: u64) -> Self {
        Self(v)
    }
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl Quantity {
    pub const fn new(v: u64) -> Self {
        Self(v)
    }
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl TimestampNs {
    pub const fn new(v: u64) -> Self {
        Self(v)
    }
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderType {
    Market,
    Limit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderStatus {
    Accepted,
    PartiallyFilled,
    Filled,
    Canceled,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub client_order_id: u64,
    pub side: Side,
    pub order_type: OrderType,
    /// 限价；市价单为 None
    pub price: Option<Price>,
    pub qty: Quantity,
    pub ts: TimestampNs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    pub aggressor_id: u64,
    pub resting_id: u64,
    pub price: Price,
    pub qty: Quantity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reject {
    pub order_id: u64,
    pub reason: String,
}

struct RestingOrder {
    id: u64,
    qty: Quantity,
}

/// 一个价位：同价订单按到达顺序排队（price-time priority 的"时间优先"）。
struct PriceLevel {
    queue: VecDeque<RestingOrder>,
    live_qty: Quantity,
}

impl PriceLevel {
    fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            live_qty: Quantity::new(0),
        }
    }
}

struct BookSide {
    levels: BTreeMap<Price, PriceLevel>,
}

impl BookSide {
    fn new() -> Self {
        Self {
            levels: BTreeMap::new(),
        }
    }
}

enum OrderState {
    Resting { side: Side, remaining: Quantity },
    Terminal(OrderStatus),
}

pub struct OrderBook {
    bids: BookSide,
    asks: BookSide,
    orders: HashMap<u64, OrderState>,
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

    /// 提交订单，返回（成交列表, 拒单原因）。
    pub fn submit(&mut self, order: Order) -> (Vec<Fill>, Option<Reject>) {
        if order.qty.get() == 0 {
            let r = Reject {
                order_id: order.client_order_id,
                reason: "zero quantity".into(),
            };
            self.orders
                .insert(order.client_order_id, OrderState::Terminal(OrderStatus::Rejected));
            return (vec![], Some(r));
        }

        match order.order_type {
            // 市价单：只吃挂单；对面为空则拒单（练习版不做回退保护）。
            OrderType::Market => {
                let opposite_has_qty = match order.side {
                    Side::Buy => self.asks.levels.values().any(|l| l.live_qty.get() > 0),
                    Side::Sell => self.bids.levels.values().any(|l| l.live_qty.get() > 0),
                };
                if !opposite_has_qty {
                    let r = Reject {
                        order_id: order.client_order_id,
                        reason: "market order against empty book".into(),
                    };
                    self.orders
                        .insert(order.client_order_id, OrderState::Terminal(OrderStatus::Rejected));
                    return (vec![], Some(r));
                }
                let (fills, remaining) =
                    self.match_against(order.side, order.client_order_id, None, order.qty);
                let status = if remaining.get() == 0 {
                    OrderStatus::Filled
                } else {
                    // 真实系统里市价单剩余量会被撤掉（不做 partial-market 挂单）
                    OrderStatus::PartiallyFilled
                };
                self.orders
                    .insert(order.client_order_id, OrderState::Terminal(status));
                (fills, None)
            }
            OrderType::Limit => {
                let limit = order.price.expect("limit order must carry a price");
                let (fills, remaining) =
                    self.match_against(order.side, order.client_order_id, Some(limit), order.qty);
                if remaining.get() == 0 {
                    self.orders
                        .insert(order.client_order_id, OrderState::Terminal(OrderStatus::Filled));
                    (fills, None)
                } else {
                    // 未成交或部分成交的剩余量挂簿
                    self.rest(order.side, order.client_order_id, limit, remaining);
                    self.orders.insert(
                        order.client_order_id,
                        OrderState::Resting {
                            side: order.side,
                            remaining,
                        },
                    );
                    (fills, None)
                }
            }
        }
    }

    /// 撤单。仅对仍挂在簿上的订单有效。
    pub fn cancel(&mut self, client_order_id: u64) -> bool {
        let side = match self.orders.get(&client_order_id) {
            Some(OrderState::Resting { side, .. }) => *side,
            _ => return false,
        };
        let book = match side {
            Side::Buy => &mut self.bids,
            Side::Sell => &mut self.asks,
        };
        // 练习版线性扫描价位；真实系统会维护 order -> level 的反向索引
        let price_opt = book
            .levels
            .iter()
            .find(|(_, l)| l.queue.iter().any(|o| o.id == client_order_id))
            .map(|(&p, _)| p);
        let Some(price) = price_opt else {
            return false;
        };
        let empty = {
            let level = book.levels.get_mut(&price).expect("just located");
            if let Some(pos) = level.queue.iter().position(|o| o.id == client_order_id) {
                let o = level.queue.remove(pos).expect("position exists");
                level.live_qty = Quantity::new(level.live_qty.get() - o.qty.get());
            }
            level.queue.is_empty()
        };
        if empty {
            book.levels.remove(&price);
        }
        self.orders
            .insert(client_order_id, OrderState::Terminal(OrderStatus::Canceled));
        true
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

    // ---- 内部 ----

    /// 以 aggressor 身份吃对面挂单。limit=None 表示市价（不限价）。
    fn match_against(
        &mut self,
        side: Side,
        aggressor_id: u64,
        limit: Option<Price>,
        mut qty: Quantity,
    ) -> (Vec<Fill>, Quantity) {
        let mut fills = Vec::new();
        let book = match side {
            Side::Buy => &mut self.asks,
            Side::Sell => &mut self.bids,
        };

        // 用 range 把可成交价位直接圈出来，代替旧版"全量遍历 + 超限 break"：
        // - 买方吃卖单：可成交 = 卖价 ≤ 限价，range(..=l) 升序即"从最便宜吃起"；
        // - 卖方吃买单：可成交 = 买价 ≥ 限价，range(l..) 升序，rev() 后从最高价吃起；
        // - 市价单：range(..) 全区间，按对面最优价顺序吃。
        // collect 成 Vec 后借用结束，下面才能可变地改 book。
        let prices_to_visit: Vec<Price> = match (side, limit) {
            (Side::Buy, Some(l)) => book
                .levels
                .range(..=l)
                .filter(|(_, lv)| lv.live_qty.get() > 0)
                .map(|(&p, _)| p)
                .collect(),
            (Side::Sell, Some(l)) => book
                .levels
                .range(l..)
                .filter(|(_, lv)| lv.live_qty.get() > 0)
                .map(|(&p, _)| p)
                .rev()
                .collect(),
            (Side::Buy, None) => book
                .levels
                .range(..)
                .filter(|(_, lv)| lv.live_qty.get() > 0)
                .map(|(&p, _)| p)
                .collect(),
            (Side::Sell, None) => book
                .levels
                .range(..)
                .filter(|(_, lv)| lv.live_qty.get() > 0)
                .map(|(&p, _)| p)
                .rev()
                .collect(),
        };

        // ---- 执行阶段：按收集顺序逐价位吃单 ----
        for price in prices_to_visit {
            if qty.get() == 0 {
                break; // aggressor 已吃完，提前结束
            }
            // 把价位数据"取出"为局部 owned 值：对 level 的修改不再与 book 的可变借用
            // 纠缠（学习点 3 的 remove/insert 技巧），完全吃完的价位顺势不再插回。
            let mut level = book.levels.remove(&price).expect("visited level exists");
            // 在同一价位内按 FIFO 逐笔吃队首订单
            while qty.get() > 0 {
                let Some(front) = level.queue.front_mut() else { break };
                // 成交量 = 双方剩余量的较小者
                let traded = Quantity::new(qty.get().min(front.qty.get()));
                // 三处状态同步扣减：队首订单剩余、价位聚合量、aggressor 剩余
                front.qty = Quantity::new(front.qty.get() - traded.get());
                level.live_qty = Quantity::new(level.live_qty.get() - traded.get());
                qty = Quantity::new(qty.get() - traded.get());
                let resting_id = front.id;
                let new_qty = front.qty;
                let filled = new_qty.get() == 0;
                // 成交回报：成交价取挂单方价位（price priority 的体现）
                fills.push(Fill {
                    aggressor_id,
                    resting_id,
                    price,
                    qty: traded,
                });
                if filled {
                    // maker 单完全成交：出队，台账直接进终态
                    level.queue.pop_front();
                    self.orders
                        .insert(resting_id, OrderState::Terminal(OrderStatus::Filled));
                } else if let Some(OrderState::Resting { remaining, .. }) =
                    self.orders.get_mut(&resting_id)
                {
                    // maker 单部分成交：台账剩余量同步更新
                    *remaining = new_qty;
                }
            }
            if !level.queue.is_empty() {
                // 价位还有剩余挂单，插回簿中；否则该价位已从簿里消失
                book.levels.insert(price, level);
            }
        }
        (fills, qty)
    }

    /// 把订单（或其剩余量）挂进簿中，成为 resting 单。
    ///
    /// 调用时机：limit 单撮合后仍有剩余量（或完全没成交）时由 `submit` 调用。
    /// 步骤：
    /// 1. 按 side 选买簿/卖簿（`&mut` 借用，独占修改）；
    /// 2. `entry(price).or_insert_with(...)`：该价位已有队列就取出来，
    ///    没有就现场建一个空价位——一次查找完成"有则取、无则建"；
    /// 3. `push_back`：新单排到同价位队尾，保证时间优先（FIFO）；
    /// 4. 同步累加 `live_qty` 缓存——凡改簿必同步它，不变量靠测试钉住。
    fn rest(&mut self, side: Side, id: u64, price: Price, qty: Quantity) {
        let book = match side {
            Side::Buy => &mut self.bids,
            Side::Sell => &mut self.asks,
        };
        let level = book.levels.entry(price).or_insert_with(PriceLevel::new);
        level.queue.push_back(RestingOrder { id, qty });
        level.live_qty = Quantity::new(level.live_qty.get() + qty.get());
    }
}
