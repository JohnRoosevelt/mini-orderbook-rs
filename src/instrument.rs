//! 合约定义与定点边界换算。
//!
//! 真实交易系统不用浮点存价格/数量，而是把小数约定成整数（定点）：
//! 每个交易对声明精度元数据（tick / 数量最小单位），进引擎时乘、出引擎时除，
//! 撮合、排序、比较全程整数——浮点连 0.1 都存不精确，不能进引擎。
//!
//! 约定（与 orderbook 的 newtype 对齐）：
//! - `Price` 内部语义 = 多少个 price tick；`Quantity` 内部语义 = 多少个 qty tick；
//! - 人类价格/数量（浮点）只出现在边界：adapter 归一化、展示、报表、测试。
//!
//! 示例（与 Binance BTCUSDT 同约定，tick=0.01、step=0.00001）：
//! - 人类 64321.55 USDT <-> 引擎 6_432_155
//! - 人类 0.00123 BTC  <-> 引擎 123

use crate::orderbook::{Price, Quantity};

/// 合约/交易对定义：一份精度与 tick 元数据，边界换算全靠它。
/// 对应真实系统（如 Nautilus Trader instrument 的
/// `price_precision` / `size_precision`）的同类概念。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instrument {
    /// 交易对名称（展示用），如 "BTCUSDT"。
    pub symbol: &'static str,
    /// 价格最小变动单位（人类浮点表示），如 0.01。
    pub tick_size: f64,
    /// 数量最小单位（人类浮点表示），如 0.00001。
    pub qty_step: f64,
}

impl Instrument {
    pub const fn new(symbol: &'static str, tick_size: f64, qty_step: f64) -> Self {
        Self {
            symbol,
            tick_size,
            qty_step,
        }
    }

    /// 人类价格 -> 引擎 Price：除以 tick 后四舍五入取整。
    /// 浮点转整数用 saturating cast：负数或非法输入落到 0，不会回绕。
    /// 前置假设 human >= 0；交易所侧另有 tick 对齐检查（见 align_to_tick）。
    pub fn price_from_human(&self, human: f64) -> Price {
        Price::new((human / self.tick_size).round() as u64)
    }

    /// 引擎 Price -> 人类价格（展示/报表用）。
    pub fn price_to_human(&self, p: Price) -> f64 {
        p.get() as f64 * self.tick_size
    }

    /// 人类数量 -> 引擎 Quantity。
    pub fn qty_from_human(&self, human: f64) -> Quantity {
        Quantity::new((human / self.qty_step).round() as u64)
    }

    /// 引擎 Quantity -> 人类数量。
    pub fn qty_to_human(&self, q: Quantity) -> f64 {
        q.get() as f64 * self.qty_step
    }
}
