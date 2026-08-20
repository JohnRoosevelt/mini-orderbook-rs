//! Instrument 定点换算测试：边界乘除、往返一致、tick 对齐。

use mini_orderbook::{Instrument, Price};

/// 与 Binance BTCUSDT 同约定：tick 0.01、qty step 0.00001
fn btc() -> Instrument {
    Instrument::new("BTCUSDT", 0.01, 0.00001)
}

#[test]
fn btc_price_roundtrip() {
    let p = btc().price_from_human(64321.55);
    assert_eq!(p.get(), 6_432_155);
    assert!((btc().price_to_human(p) - 64321.55).abs() < 1e-9);
}

#[test]
fn btc_qty_roundtrip() {
    let q = btc().qty_from_human(0.00123);
    assert_eq!(q.get(), 123);
    assert!((btc().qty_to_human(q) - 0.00123).abs() < 1e-9);
}

#[test]
fn align_to_tick_truncates() {
    // tick=10：64321.57 -> 6_432_157，截断对齐为 6_432_150
    let aligned = Price::new(6_432_157).align_to_tick(Price::new(10));
    assert_eq!(aligned.get(), 6_432_150);
    // 已对齐的保持不变
    let on_grid = Price::new(6_432_150);
    assert_eq!(on_grid.align_to_tick(Price::new(10)), on_grid);
}

#[test]
fn negative_input_saturates_to_zero() {
    // 浮点 -> 整数是 saturating cast：负数落到 0 而不是回绕
    assert_eq!(btc().price_from_human(-5.0).get(), 0);
    assert_eq!(btc().price_from_human(0.0).get(), 0);
    assert_eq!(btc().qty_from_human(-0.001).get(), 0);
}
