//! 限价订单簿核心：BTreeMap 维护价格优先，VecDeque 维护时间优先。

use std::collections::{BTreeMap, HashMap, VecDeque};

/// 价格用整数（最小 tick 单位）表示，避免浮点误差——真实系统的通用做法。
pub type Price = u64;
pub type Quantity = u64;
pub type TimestampNs = u64;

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
    #[allow(dead_code)]
    ts: TimestampNs,
}

/// 一个价位：同价订单按到达时间排队（price-time priority 的"时间优先"）。
struct PriceLevel {
    price: Price,
    queue: VecDeque<RestingOrder>,
    live_qty: Quantity,
}

impl PriceLevel {
    fn new(price: Price) -> Self {
        Self {
            price,
            queue: VecDeque::new(),
            live_qty: 0,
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
        if order.qty == 0 {
            let r = Reject {
                order_id: order.client_order_id,
                reason: "zero quantity".into(),
            };
            self.orders
                .insert(order.client_order_id, OrderState::Terminal(OrderStatus::Rejected));
            return (vec![], Some(r));
        }

        match order.order_type {
            // 市价单：不吃限价、只吃挂单；对面为空则拒单（练习版不做回退保护）。
            OrderType::Market => {
                let opposite_has_qty = match order.side {
                    Side::Buy => self.asks.levels.values().any(|l| l.live_qty > 0),
                    Side::Sell => self.bids.levels.values().any(|l| l.live_qty > 0),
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
                let (fills, remaining) = self.match_against(order.side, order.client_order_id, None, order.qty);
                let status = if remaining == 0 {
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
                if remaining == 0 {
                    self.orders
                        .insert(order.client_order_id, OrderState::Terminal(OrderStatus::Filled));
                    (fills, None)
                } else if fills.is_empty() {
                    // 未成交，整单挂簿
                    self.rest(order.side, order.client_order_id, limit, remaining, order.ts);
                    self.orders.insert(
                        order.client_order_id,
                        OrderState::Resting {
                            side: order.side,
                            remaining,
                        },
                    );
                    (fills, None)
                } else {
                    // 部分成交，剩余挂簿
                    self.rest(order.side, order.client_order_id, limit, remaining, order.ts);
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
        // 找到该订单所在价位并移除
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
                level.live_qty = level.live_qty.saturating_sub(o.qty);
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
        self.bids.levels.keys().next_back().copied()
    }

    pub fn best_ask(&self) -> Option<Price> {
        self.asks.levels.keys().next().copied()
    }

    pub fn spread(&self) -> Option<Price> {
        match (self.best_bid(), self.best_ask()) {
            (Some(b), Some(a)) => Some(a.saturating_sub(b)),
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
            .filter(|(_, l)| l.live_qty > 0)
            .map(|(p, l)| (*p, l.live_qty));
        match side {
            Side::Buy => it.rev().collect(),
            Side::Sell => it.collect(),
        }
    }

    pub fn status(&self, client_order_id: u64) -> Option<OrderStatus> {
        match self.orders.get(&client_order_id) {
            Some(OrderState::Resting { remaining, .. }) => Some(if *remaining > 0 {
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

        let mut prices_to_visit = Vec::new();
        for (&price, level) in book.levels.iter() {
            if level.live_qty == 0 {
                continue;
            }
            match (side, limit) {
                (Side::Buy, Some(l)) if price > l => break, // 卖单太贵，不吃
                (Side::Sell, Some(l)) if price < l => break, // 买单太便宜，不吃
                _ => {}
            }
            prices_to_visit.push(price);
        }

        for price in prices_to_visit {
            if qty == 0 {
                break;
            }
            let mut level = book.levels.remove(&price).expect("visited level exists");
            while qty > 0 {
                let Some(front) = level.queue.front_mut() else { break };
                let traded = qty.min(front.qty);
                front.qty -= traded;
                level.live_qty -= traded;
                qty -= traded;
                let resting_id = front.id;
                let new_qty = front.qty;
                let filled = new_qty == 0;
                fills.push(Fill {
                    aggressor_id,
                    resting_id,
                    price,
                    qty: traded,
                });
                if filled {
                    level.queue.pop_front();
                    self.orders
                        .insert(resting_id, OrderState::Terminal(OrderStatus::Filled));
                } else if let Some(OrderState::Resting { remaining, .. }) =
                    self.orders.get_mut(&resting_id)
                {
                    *remaining = new_qty;
                }
            }
            if !level.queue.is_empty() {
                book.levels.insert(price, level);
            }
        }
        (fills, qty)
    }

    fn rest(&mut self, side: Side, id: u64, price: Price, qty: Quantity, ts: TimestampNs) {
        let book = match side {
            Side::Buy => &mut self.bids,
            Side::Sell => &mut self.asks,
        };
        let level = book
            .levels
            .entry(price)
            .or_insert_with(|| PriceLevel::new(price));
        level.queue.push_back(RestingOrder { id, qty, ts });
        level.live_qty += qty;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit(id: u64, side: Side, price: Price, qty: Quantity, ts: u64) -> Order {
        Order {
            client_order_id: id,
            side,
            order_type: OrderType::Limit,
            price: Some(price),
            qty,
            ts,
        }
    }

    fn market(id: u64, side: Side, qty: Quantity) -> Order {
        Order {
            client_order_id: id,
            side,
            order_type: OrderType::Market,
            price: None,
            qty,
            ts: 0,
        }
    }

    #[test]
    fn resting_orders_form_spread() {
        let mut ob = OrderBook::new();
        ob.submit(limit(1, Side::Buy, 100, 10, 1));
        ob.submit(limit(2, Side::Sell, 101, 20, 2));
        assert_eq!(ob.best_bid(), Some(100));
        assert_eq!(ob.best_ask(), Some(101));
        assert_eq!(ob.spread(), Some(1));
        assert_eq!(ob.depth(Side::Sell), vec![(101, 20)]);
    }

    #[test]
    fn market_buy_walks_ask_levels() {
        let mut ob = OrderBook::new();
        ob.submit(limit(1, Side::Sell, 101, 30, 1));
        ob.submit(limit(2, Side::Sell, 102, 20, 2));
        let (fills, rej) = ob.submit(market(3, Side::Buy, 40));
        assert!(rej.is_none());
        assert_eq!(
            fills,
            vec![
                Fill { aggressor_id: 3, resting_id: 1, price: 101, qty: 30 },
                Fill { aggressor_id: 3, resting_id: 2, price: 102, qty: 10 },
            ]
        );
        assert_eq!(ob.status(3), Some(OrderStatus::Filled));
        assert_eq!(ob.depth(Side::Sell), vec![(102, 10)]);
    }

    #[test]
    fn crossing_limit_trades_at_resting_price() {
        let mut ob = OrderBook::new();
        ob.submit(limit(1, Side::Sell, 100, 50, 1));
        // 买方限价更高，但以挂单方价格 100 成交（price priority）
        let (fills, rej) = ob.submit(limit(2, Side::Buy, 105, 80, 2));
        assert!(rej.is_none());
        assert_eq!(fills, vec![Fill { aggressor_id: 2, resting_id: 1, price: 100, qty: 50 }]);
        // 剩余 30 挂在 105
        assert_eq!(ob.best_bid(), Some(105));
        assert_eq!(ob.status(2), Some(OrderStatus::Accepted));
    }

    #[test]
    fn price_time_priority() {
        let mut ob = OrderBook::new();
        ob.submit(limit(1, Side::Sell, 100, 10, 1));
        ob.submit(limit(2, Side::Sell, 100, 10, 2));
        let (fills, _) = ob.submit(market(3, Side::Buy, 10));
        assert_eq!(fills[0].resting_id, 1, "earlier resting order must fill first");
        assert_eq!(ob.status(1), Some(OrderStatus::Filled));
        assert_eq!(ob.status(2), Some(OrderStatus::Accepted));
    }

    #[test]
    fn cancel_resting_order() {
        let mut ob = OrderBook::new();
        ob.submit(limit(1, Side::Buy, 100, 10, 1));
        assert!(ob.cancel(1));
        assert_eq!(ob.status(1), Some(OrderStatus::Canceled));
        assert_eq!(ob.best_bid(), None);
        assert!(!ob.cancel(1), "double cancel must fail");
        assert!(!ob.cancel(999), "unknown order id");
    }

    #[test]
    fn market_order_against_empty_book_is_rejected() {
        let mut ob = OrderBook::new();
        let (fills, rej) = ob.submit(market(1, Side::Buy, 5));
        assert!(fills.is_empty());
        assert!(rej.is_some());
        assert_eq!(ob.status(1), Some(OrderStatus::Rejected));
    }

    #[test]
    fn zero_qty_is_rejected() {
        let mut ob = OrderBook::new();
        let (_, rej) = ob.submit(limit(1, Side::Buy, 100, 0, 1));
        assert!(rej.is_some());
    }
}
