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

/// 数量：最小可交易单位计数的整数，newtype 防止与 Price 混传。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quantity(u64);

/// 时间戳：整数纳秒（与 mktdata-pipeline 的 schema 同一约定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimestampNs(u64);

impl Price {
    pub const fn new(v: u64) -> Self {
        Self(v)
    }
    pub const fn get(self) -> u64 {
        self.0
    }
    /// tick 对齐：向零截断到最近的 tick 网格价。
    /// 交易所对未对齐 tick 的限价单会拒单，入场前用它做 post 前处理。
    pub fn align_to_tick(self, tick: Self) -> Self {
        debug_assert!(tick.get() > 0, "tick must be positive");
        Price::new(self.get() / tick.get() * tick.get())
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

/// 订单方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

/// 订单类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderType {
    /// 市价单：只吃单、不挂簿（天然立即或取消，TIF 无额外效果）。
    Market,
    /// 限价单：限价内吃单，剩余量处理由 `tif` 决定（GTC 挂簿 / IOC 撤销）。
    Limit,
}

/// 订单有效期/执行修饰（Time in Force），术语表见 README 附录 A。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeInForce {
    /// Good Till Cancel：剩余量挂簿直到撤单（默认）。
    Gtc,
    /// Immediate or Cancel：立即吃单，剩余量作废撤销、绝不挂簿。
    Ioc,
    /// Fill or Kill：要么整单立即全成，要么整单拒掉，不允许部分成交。
    Fok,
}

/// 对外状态标签（与内部台账 OrderState 的映射见 `status()`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderStatus {
    /// 在簿上挂着（由 Resting + remaining > 0 现场推导）。
    Accepted,
    /// 部分成交、剩余作废（市价单 / IOC 的语义）。
    PartiallyFilled,
    /// 完全成交。
    Filled,
    /// 已撤单。
    Canceled,
    /// 被拒绝（零量、空簿市价单等）。
    Rejected,
}

/// 客户提交的订单，`submit()` 的完整输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// 客户订单号：外部主键，撤单/查询/成交回报都靠它。
    pub client_order_id: u64,
    /// 买或卖。
    pub side: Side,
    /// 市价或限价。
    pub order_type: OrderType,
    /// 限价；市价单为 None（用 Option 把"可能没有"建模进类型）。
    pub price: Option<Price>,
    /// 委托量。
    pub qty: Quantity,
    /// 有效期修饰；对市价单无额外效果（市价本身即立即或取消）。
    pub tif: TimeInForce,
    /// post-only：只当 maker 提供流动性；若会与簿交叉（立即成交）则拒单。
    pub post_only: bool,
    /// 到达时间戳。注意练习版"时间优先"实际由 submit 调用顺序决定，
    /// ts 是信息字段；真实系统以网关打戳排序。
    pub ts: TimestampNs,
}

/// 一笔成交回报：谁和谁、以什么价、成了多少量。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fill {
    /// 主动方（吃单方 / aggressor）订单号。
    pub aggressor_id: u64,
    /// 被动方（挂单方 / maker）订单号。
    pub resting_id: u64,
    /// 成交价：取挂单方价位（price priority 的体现）。
    pub price: Price,
    /// 成交量。
    pub qty: Quantity,
}

/// 拒单回报：前置检查未通过，订单未进簿。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reject {
    /// 被拒订单的客户订单号。
    pub order_id: u64,
    /// 拒单原因（真实系统用枚举错误码，练习版用字符串）。
    pub reason: String,
}

/// 簿中一笔挂单的内部表示：side/price 不存这里——
/// 它们分别由所在 BookSide 和价位 key 表达，避免冗余和不一致。
struct RestingOrder {
    /// 客户订单号，与 `orders` 台账关联。
    id: u64,
    /// 剩余未成交量，撮合时扣减，减到 0 出队。
    qty: Quantity,
}

/// 一个价位：同价订单按到达顺序排队（price-time priority 的"时间优先"）。
struct PriceLevel {
    /// 同价订单队列，队首→队尾 = 到达先后，撮合从队首吃起（FIFO）。
    queue: VecDeque<RestingOrder>,
    /// 该价位剩余量聚合缓存 = queue 内各订单 qty 之和。
    /// 目的：depth/best 等查询不必每次扫队列求和；
    /// 代价：凡改簿（submit/撮合/cancel）必须同步它，不变量靠测试钉住。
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

/// 单侧（买簿或卖簿）的全部价位。
struct BookSide {
    /// key = 价格（BTreeMap 升序即"价格优先"），value = 该价位队列。
    /// 选 BTreeMap 是为了有序：极值（best bid/ask）、有序迭代（depth）、
    /// 范围查询（撮合）都是 O(log n) 级；代价是点查常数大于 HashMap。
    levels: BTreeMap<Price, PriceLevel>,
}

impl BookSide {
    fn new() -> Self {
        Self {
            levels: BTreeMap::new(),
        }
    }
}

/// 订单内部生命周期台账（状态机），与对外标签 OrderStatus 是两层：
/// - Resting：在簿上等待撮合，携带"在哪侧 + 剩余量"——撤单与撮合各自需要的数据；
/// - Terminal：Filled/Canceled/Rejected，进入后没有出口。
/// 用枚举让"已成交却还有剩余量"这类非法组合无法被表示。
enum OrderState {
    Resting { side: Side, remaining: Quantity },
    Terminal(OrderStatus),
}

/// 整个订单簿 = 两侧簿 + 一张全局订单台账。
pub struct OrderBook {
    /// 买簿（bids）：最优 = 最高价（升序的最大键）。
    bids: BookSide,
    /// 卖簿（asks）：最优 = 最低价（升序的最小键）。
    asks: BookSide,
    /// 订单号 → 状态台账：撤单/查询 O(1)。
    /// 注意数据双份存放（这里 + 价位队列），同步靠代码纪律、不变量靠测试钉住。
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

    /// 提交订单，订单生命周期的入口：预检 -> 撮合 -> 挂簿。
    /// 返回（成交列表, 拒单原因）互斥：被拒则不产生任何成交。
    pub fn submit(&mut self, order: Order) -> (Vec<Fill>, Option<Reject>) {
        // 预检 1：零量直接拒单。真实系统这里是一整排检查
        // （tick 对齐、限额、会话状态等），台账同步记 Rejected。
        if order.qty.get() == 0 {
            return self.reject(order.client_order_id, "zero quantity");
        }

        match order.order_type {
            // 市价单路径：只吃单、绝不挂簿。
            OrderType::Market => {
                // 预检 2：对面空簿拒单——没有可吃量的市价单不能进场。
                if self.crossable_levels(order.side, None).is_empty() {
                    return self.reject(order.client_order_id, "market order against empty book");
                }
                // 预检 3：post-only 必须不吃单，市价单必吃，直接拒。
                if order.post_only {
                    return self.reject(order.client_order_id, "post-only market order");
                }
                // 预检 4：FOK 要求整单立即可成。
                if order.tif == TimeInForce::Fok
                    && self.available_qty(order.side, None) < order.qty
                {
                    return self.reject(order.client_order_id, "FOK cannot fill fully");
                }
                // limit=None 撮合：不限价，按对面最优价顺序吃。
                let (fills, remaining) =
                    self.match_against(order.side, order.client_order_id, None, order.qty);
                // 市价单剩余量作废、绝不挂簿（不做 partial-market 挂单）。
                let status = if remaining.get() == 0 {
                    OrderStatus::Filled
                } else {
                    OrderStatus::PartiallyFilled
                };
                self.orders
                    .insert(order.client_order_id, OrderState::Terminal(status));
                (fills, None)
            }
            // 限价单路径：限价内吃单，剩余量处理由 tif/post_only 决定。
            OrderType::Limit => {
                // 限价单必须带价。练习版用 Option + expect；
                // 更严格的建模是把市价/限价拆成两种结构体，让错配无法表示。
                let limit = order.price.expect("limit order must carry a price");
                // 预检 3：post-only 不得与簿交叉——会立即成交就违背 maker-only。
                if order.post_only && !self.crossable_levels(order.side, Some(limit)).is_empty() {
                    return self.reject(order.client_order_id, "post-only would cross book");
                }
                // 预检 4：FOK 要求整单立即可成，否则整单拒掉（不允许部分成交）。
                if order.tif == TimeInForce::Fok
                    && self.available_qty(order.side, Some(limit)) < order.qty
                {
                    return self.reject(order.client_order_id, "FOK cannot fill fully");
                }
                // 撮合：只吃限价内可成交的价位。
                let (fills, remaining) =
                    self.match_against(order.side, order.client_order_id, Some(limit), order.qty);
                if remaining.get() == 0 {
                    // 完全成交：台账直接进终态，不挂簿。
                    self.orders
                        .insert(order.client_order_id, OrderState::Terminal(OrderStatus::Filled));
                    (fills, None)
                } else if order.tif == TimeInForce::Ioc {
                    // IOC：剩余量作废撤销、绝不挂簿（零成交时即"立即取消"）。
                    self.orders.insert(
                        order.client_order_id,
                        OrderState::Terminal(OrderStatus::PartiallyFilled),
                    );
                    (fills, None)
                } else {
                    // GTC：未成交/部分成交：剩余量挂簿，并在台账登记 Resting
                    // （簿与台账是双份存放，这里必须同步一致）。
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

    /// 撤单。仅对仍挂在簿上的订单有效，返回是否成功。
    /// 流程：查台账定侧 -> 定位价位 -> 出队 -> 同步聚合量 -> 清理空价位 -> 台账终态。
    pub fn cancel(&mut self, client_order_id: u64) -> bool {
        // 1. 查台账：只有 Resting 可撤；终态（已成交/已拒/已撤/未知）一律 false——
        //    即状态机"终态无出口"，重复撤单因此天然失败。
        let side = match self.orders.get(&client_order_id) {
            Some(OrderState::Resting { side, .. }) => *side,
            _ => return false,
        };
        // 2. 用台账里记的 side 选要操作的簿侧。
        let book = match side {
            Side::Buy => &mut self.bids,
            Side::Sell => &mut self.asks,
        };
        // 3. 定位含该订单的价位。练习版线性扫价位 O(价位数)；
        //    真实系统维护 order id -> 价位 的反向索引，cancel 做到 O(log n)。
        let price_opt = book
            .levels
            .iter()
            .find(|(_, l)| l.queue.iter().any(|o| o.id == client_order_id))
            .map(|(&p, _)| p);
        let Some(price) = price_opt else {
            return false;
        };
        // 4. 从队列移除该单并同步扣 live_qty；块表达式返回"价位是否变空"，
        //    交给下一步决定是否清理价位。
        let empty = {
            let level = book.levels.get_mut(&price).expect("just located");
            if let Some(pos) = level.queue.iter().position(|o| o.id == client_order_id) {
                let o = level.queue.remove(pos).expect("position exists");
                level.live_qty = Quantity::new(level.live_qty.get() - o.qty.get());
            }
            level.queue.is_empty()
        };
        // 5. 空价位从簿里删除，维护"簿中无空价位"不变量（与 match_against 一致）。
        if empty {
            book.levels.remove(&price);
        }
        // 6. 台账进终态 Canceled。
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

    /// 统一拒单：台账记 Rejected，返回（无成交, 拒单原因）。
    fn reject(&mut self, order_id: u64, reason: &str) -> (Vec<Fill>, Option<Reject>) {
        self.orders
            .insert(order_id, OrderState::Terminal(OrderStatus::Rejected));
        (
            vec![],
            Some(Reject {
                order_id,
                reason: reason.into(),
            }),
        )
    }

    /// 只读范围查询：aggressor 在限价内可成交的价位（含空价位需调用方过滤），
    /// 成交顺序 = 返回顺序（买方升序吃最便宜、卖方降序吃最高价）。
    /// limit=None 表示不限价（市价单），返回对面全部价位。
    fn crossable_levels(&self, side: Side, limit: Option<Price>) -> Vec<Price> {
        let book = match side {
            Side::Buy => &self.asks,
            Side::Sell => &self.bids,
        };
        match (side, limit) {
            (Side::Buy, Some(l)) => book.levels.range(..=l).map(|(&p, _)| p).collect(),
            (Side::Sell, Some(l)) => book.levels.range(l..).map(|(&p, _)| p).rev().collect(),
            (Side::Buy, None) => book.levels.range(..).map(|(&p, _)| p).collect(),
            (Side::Sell, None) => book.levels.range(..).map(|(&p, _)| p).rev().collect(),
        }
    }

    /// 限价内可成交总量 = 各非空价位 live_qty 之和（FOK 预检查用）。
    fn available_qty(&self, side: Side, limit: Option<Price>) -> Quantity {
        let book = match side {
            Side::Buy => &self.asks,
            Side::Sell => &self.bids,
        };
        let total: u64 = self
            .crossable_levels(side, limit)
            .iter()
            .filter_map(|p| book.levels.get(p))
            .filter(|lv| lv.live_qty.get() > 0)
            .map(|lv| lv.live_qty.get())
            .sum();
        Quantity::new(total)
    }

    /// 以 aggressor 身份吃对面挂单。limit=None 表示市价（不限价）。
    fn match_against(
        &mut self,
        side: Side,
        aggressor_id: u64,
        limit: Option<Price>,
        mut qty: Quantity,
    ) -> (Vec<Fill>, Quantity) {
        let mut fills = Vec::new();

        // 可成交价位在不可变借用块内圈出（块结束后借用归还），
        // 下面取 book 的可变借用才不会冲突（学习点 3 的同款思路）。
        let prices_to_visit: Vec<Price> = {
            let book = match side {
                Side::Buy => &self.asks,
                Side::Sell => &self.bids,
            };
            self.crossable_levels(side, limit)
                .into_iter()
                .filter(|p| book.levels.get(p).map_or(false, |lv| lv.live_qty.get() > 0))
                .collect()
        };
        let book = match side {
            Side::Buy => &mut self.asks,
            Side::Sell => &mut self.bids,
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
