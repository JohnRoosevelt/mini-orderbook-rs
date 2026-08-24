//! 订单簿数据结构 + 只读查询（best/spread/depth/status）。
//! 写操作（submit/cancel/matching）在子模块 `matching`：
//! 同模块树内可访问私有字段，对外仍是 `OrderBook` 一个入口类型。
//!
//! 同价队列用**侵入式双向链表**（节点自带 prev/next，摘除 O(1)），
//! 节点驻留在每侧簿的 arena（Vec 内存池）中，链表只存下标——
//! 这是真实撮合引擎的标准形状（VecDeque 的中间删除是 O(n)）。

pub(crate) mod matching;

use std::collections::{BTreeMap, HashMap};

use crate::types::{OrderStatus, Price, Quantity, Side};

/// 节点下标（arena 内索引）。u32 足够：同一时刻簿上挂单数远小于 40 亿。
pub(crate) type NodeId = u32;

/// 侵入式链表节点：prev/next 就在节点自己身上，摘除 = 改两个指针，O(1)。
pub(crate) struct Node {
    /// 客户订单号，与 `orders` 台账关联。
    pub(crate) id: u64,
    /// 剩余未成交量。节点上的 qty 是"剩余量"的唯一事实源，台账不再复制它。
    pub(crate) qty: Quantity,
    pub(crate) prev: Option<NodeId>,
    pub(crate) next: Option<NodeId>,
}

/// 节点内存池（arena）：节点住在 Vec 里、以下标标识，空槽经 free list 回收。
/// 选 arena 的两个理由：
/// 1. 下标稳定（Vec 只增不挪），链表存下标就不会有 Rust 自引用借用问题——
///    这是"Rust 写侵入式链表"的惯用解法；
/// 2. 撤单/成交释放的槽位被后续挂单复用，避免频繁分配（贴近真实引擎的节点池）。
pub(crate) struct Arena {
    nodes: Vec<Node>,
    free: Vec<NodeId>,
}

impl Arena {
    /// capacity 按预期峰值挂单数给足，交易时段内不再扩容——
    /// 把"运行时不确定的扩容成本"提前到启动期一次性付清（扩容优化要点）。
    /// 传 0 即按需增长（冷启动会经历若干次翻倍扩容）。
    fn with_capacity(capacity: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(capacity),
            free: Vec::new(),
        }
    }

    fn alloc(&mut self, id: u64, qty: Quantity) -> NodeId {
        match self.free.pop() {
            Some(n) => {
                self.nodes[n as usize] = Node {
                    id,
                    qty,
                    prev: None,
                    next: None,
                };
                n
            }
            None => {
                self.nodes.push(Node {
                    id,
                    qty,
                    prev: None,
                    next: None,
                });
                (self.nodes.len() - 1) as NodeId
            }
        }
    }

    fn get(&self, n: NodeId) -> &Node {
        &self.nodes[n as usize]
    }

    fn get_mut(&mut self, n: NodeId) -> &mut Node {
        &mut self.nodes[n as usize]
    }

    /// 归还槽位并清零数据，防止游离下标误用出脏值。
    fn release(&mut self, n: NodeId) {
        self.nodes[n as usize] = Node {
            id: 0,
            qty: Quantity::new(0),
            prev: None,
            next: None,
        };
        self.free.push(n);
    }
}

/// 一个价位：同价订单以双向链表排队（head→tail = 到达先后 = 时间优先）。
pub(crate) struct PriceLevel {
    pub(crate) head: Option<NodeId>,
    pub(crate) tail: Option<NodeId>,
    /// 该价位剩余量聚合缓存 = 链上各节点 qty 之和。
    /// 目的：depth 等查询不必每次扫链求和；
    /// 代价：凡改簿必须同步它，不变量靠测试钉住。
    pub(crate) live_qty: Quantity,
}

impl PriceLevel {
    fn new() -> Self {
        Self {
            head: None,
            tail: None,
            live_qty: Quantity::new(0),
        }
    }
}

/// 单侧（买簿或卖簿）的全部价位。
pub(crate) struct BookSide {
    /// key = 价格（BTreeMap 升序即"价格优先"），value = 该价位链表头尾。
    pub(crate) levels: BTreeMap<Price, PriceLevel>,
    /// 本侧节点内存池：所有节点驻留于此，摘除的槽位经 free list 复用。
    pub(crate) arena: Arena,
}

impl BookSide {
    /// capacity = 本侧预期峰值挂单数（节点池预留；BTreeMap 增量生长无需预留）。
    fn with_capacity(capacity: usize) -> Self {
        Self {
            levels: BTreeMap::new(),
            arena: Arena::with_capacity(capacity),
        }
    }

    /// 新订单挂到指定价位队尾（FIFO = 时间优先），返回节点下标。
    /// 一次 entry 查找完成"价位有则取、无则建"，再 O(1) 接链尾。
    pub(crate) fn rest_order(&mut self, price: Price, id: u64, qty: Quantity) -> NodeId {
        let node = self.arena.alloc(id, qty);
        let level = self.levels.entry(price).or_insert_with(PriceLevel::new);
        match level.tail {
            Some(t) => {
                self.arena.get_mut(t).next = Some(node);
                self.arena.get_mut(node).prev = Some(t);
            }
            None => level.head = Some(node),
        }
        level.tail = Some(node);
        level.live_qty = Quantity::new(level.live_qty.get() + qty.get());
        node
    }

    /// 把节点从所在价位链表摘除：改两个指针 O(1)，live_qty 扣节点当前 qty，
    /// 归还槽位；价位变空则顺手从簿中删除（维护"簿中无空价位"不变量）。
    /// 调用方需保证节点 qty 已是最新（完全成交先扣成 0 再摘；撤单则带着剩余量摘）。
    pub(crate) fn unlink(&mut self, price: Price, node: NodeId) {
        let (prev, next, qty) = {
            let n = self.arena.get(node);
            (n.prev, n.next, n.qty)
        };
        let level = self.levels.get_mut(&price).expect("node's level exists");
        match prev {
            Some(p) => self.arena.get_mut(p).next = next,
            None => level.head = next,
        }
        match next {
            Some(x) => self.arena.get_mut(x).prev = prev,
            None => level.tail = prev,
        }
        level.live_qty = Quantity::new(level.live_qty.get() - qty.get());
        let empty = level.head.is_none();
        if empty {
            self.levels.remove(&price);
        }
        self.arena.release(node);
    }
}

/// 订单内部生命周期台账（状态机）。注意 Resting 本身就是**反向索引**：
/// side 定哪侧簿、price+node 直接定位链表节点——cancel 全程 O(1)，不扫簿。
pub(crate) enum OrderState {
    Resting {
        side: Side,
        price: Price,
        node: NodeId,
    },
    Terminal(OrderStatus),
}

/// 整个订单簿 = 两侧簿 + 一张全局订单台账。
pub struct OrderBook {
    /// 买簿（bids）：最优 = 最高价（升序的最大键）。
    pub(crate) bids: BookSide,
    /// 卖簿（asks）：最优 = 最低价（升序的最小键）。
    pub(crate) asks: BookSide,
    /// 订单号 → 状态台账（反向索引）：撤单/查询 O(1)。
    /// 簿与台账是同一状态的两份投影，同步靠代码纪律、不变量靠测试钉住。
    pub(crate) orders: HashMap<u64, OrderState>,
}

impl Default for OrderBook {
    fn default() -> Self {
        Self::new()
    }
}

impl OrderBook {
    pub fn new() -> Self {
        Self::with_capacity(0, 0)
    }

    /// 预分配构造：把扩容成本提前到启动期，交易时段内零扩容。
    ///
    /// - `max_resting_per_side`：单侧预期峰值挂单数 → 两侧节点池预留；
    /// - `max_orders`：预期同时在簿订单数上限 → 台账 HashMap 预留，避免
    ///   装载因子到 7/8 时触发全量 rehash（O(n) 一次性卡顿）。
    ///
    /// 参数按部署环境的峰值估计给足即可；估得偏大只多占一次性的启动内存。
    pub fn with_capacity(max_resting_per_side: usize, max_orders: usize) -> Self {
        Self {
            bids: BookSide::with_capacity(max_resting_per_side),
            asks: BookSide::with_capacity(max_resting_per_side),
            orders: HashMap::with_capacity(max_orders),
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
            // 剩余量的唯一事实源在节点上，经反向索引 O(1) 取到。
            Some(OrderState::Resting { side, node, .. }) => {
                let book = match side {
                    Side::Buy => &self.bids,
                    Side::Sell => &self.asks,
                };
                Some(if book.arena.get(*node).qty.get() > 0 {
                    OrderStatus::Accepted
                } else {
                    OrderStatus::Filled
                })
            }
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
