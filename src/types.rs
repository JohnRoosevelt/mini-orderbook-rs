//! 全 crate 共享的类型词汇表：newtype 单位、方向/类型/状态枚举、对外消息结构。
//! 这些类型是 orderbook 与 instrument 两个模块的公共语言，单独成模块避免循环依赖。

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
