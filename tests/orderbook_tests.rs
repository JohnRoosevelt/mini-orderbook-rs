//! 集成测试：tests/ 目录下的文件各自编译为独立 crate，
//! 只能通过 lib 的公共 API 访问——这顺带保证了公共接口是自足的。

use mini_orderbook::*;

fn limit(id: u64, side: Side, price: u64, qty: u64, ts: u64) -> Order {
    Order {
        client_order_id: id,
        side,
        order_type: OrderType::Limit,
        price: Some(Price::new(price)),
        qty: Quantity::new(qty),
        tif: TimeInForce::Gtc,
        post_only: false,
        ts: TimestampNs::new(ts),
    }
}

fn market(id: u64, side: Side, qty: u64) -> Order {
    Order {
        client_order_id: id,
        side,
        order_type: OrderType::Market,
        price: None,
        qty: Quantity::new(qty),
        tif: TimeInForce::Gtc,
        post_only: false,
        ts: TimestampNs::new(0),
    }
}

#[test]
fn resting_orders_form_spread() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Buy, 100, 10, 1));
    ob.submit(limit(2, Side::Sell, 101, 20, 2));
    assert_eq!(ob.best_bid(), Some(Price::new(100)));
    assert_eq!(ob.best_ask(), Some(Price::new(101)));
    assert_eq!(ob.spread(), Some(Price::new(1)));
    assert_eq!(
        ob.depth(Side::Sell),
        vec![(Price::new(101), Quantity::new(20))]
    );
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
            Fill {
                aggressor_id: 3,
                resting_id: 1,
                price: Price::new(101),
                qty: Quantity::new(30)
            },
            Fill {
                aggressor_id: 3,
                resting_id: 2,
                price: Price::new(102),
                qty: Quantity::new(10)
            },
        ]
    );
    assert_eq!(ob.status(3), Some(OrderStatus::Filled));
    assert_eq!(
        ob.depth(Side::Sell),
        vec![(Price::new(102), Quantity::new(10))]
    );
}

#[test]
fn crossing_limit_trades_at_resting_price() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 50, 1));
    // 买方限价更高，但以挂单方价格 100 成交（price priority）
    let (fills, rej) = ob.submit(limit(2, Side::Buy, 105, 80, 2));
    assert!(rej.is_none());
    assert_eq!(
        fills,
        vec![Fill {
            aggressor_id: 2,
            resting_id: 1,
            price: Price::new(100),
            qty: Quantity::new(50)
        }]
    );
    // 剩余 30 挂在 105
    assert_eq!(ob.best_bid(), Some(Price::new(105)));
    assert_eq!(ob.status(2), Some(OrderStatus::Accepted));
}

#[test]
fn price_time_priority() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    ob.submit(limit(2, Side::Sell, 100, 10, 2));
    let (fills, _) = ob.submit(market(3, Side::Buy, 10));
    assert_eq!(
        fills[0].resting_id, 1,
        "earlier resting order must fill first"
    );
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
fn sell_limit_trades_from_highest_bid_first() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Buy, 99, 10, 1));
    ob.submit(limit(2, Side::Buy, 100, 10, 2));
    // 卖方限价 99：能吃 99、100 两档，必须先吃最高买价 100（price priority）
    let (fills, rej) = ob.submit(limit(3, Side::Sell, 99, 15, 3));
    assert!(rej.is_none());
    assert_eq!(
        fills,
        vec![
            Fill {
                aggressor_id: 3,
                resting_id: 2,
                price: Price::new(100),
                qty: Quantity::new(10)
            },
            Fill {
                aggressor_id: 3,
                resting_id: 1,
                price: Price::new(99),
                qty: Quantity::new(5)
            },
        ]
    );
}

#[test]
fn market_sell_walks_bid_levels_from_top() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Buy, 99, 10, 1));
    ob.submit(limit(2, Side::Buy, 100, 10, 2));
    let (fills, rej) = ob.submit(market(3, Side::Sell, 15));
    assert!(rej.is_none());
    assert_eq!(fills[0].price, Price::new(100), "must hit best bid first");
    assert_eq!(fills[1].price, Price::new(99));
}

#[test]
fn zero_qty_is_rejected() {
    let mut ob = OrderBook::new();
    let (_, rej) = ob.submit(limit(1, Side::Buy, 100, 0, 1));
    assert!(rej.is_some());
}

fn with_tif(mut o: Order, tif: TimeInForce) -> Order {
    o.tif = tif;
    o
}

fn with_post_only(mut o: Order) -> Order {
    o.post_only = true;
    o
}

#[test]
fn ioc_partial_fill_rest_canceled() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    let (fills, rej) = ob.submit(with_tif(limit(2, Side::Buy, 100, 25, 2), TimeInForce::Ioc));
    assert!(rej.is_none());
    assert_eq!(fills.len(), 1);
    assert_eq!(fills[0].qty, Quantity::new(10));
    assert_eq!(ob.status(2), Some(OrderStatus::PartiallyFilled));
    // 剩余 15 作废，绝不挂簿
    assert_eq!(ob.best_bid(), None);
}

#[test]
fn ioc_zero_fill_is_canceled_not_rested() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    // 限价 99 无可成交价位：零成交也要"立即取消"而非拒单
    let (fills, rej) = ob.submit(with_tif(limit(2, Side::Buy, 99, 5, 2), TimeInForce::Ioc));
    assert!(rej.is_none());
    assert!(fills.is_empty());
    assert_eq!(ob.status(2), Some(OrderStatus::PartiallyFilled));
    assert_eq!(ob.best_bid(), None);
}

#[test]
fn ioc_full_fill_is_filled() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    let (_, rej) = ob.submit(with_tif(limit(2, Side::Buy, 100, 10, 2), TimeInForce::Ioc));
    assert!(rej.is_none());
    assert_eq!(ob.status(2), Some(OrderStatus::Filled));
}

#[test]
fn fok_insufficient_qty_rejected_without_touching_book() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    let (fills, rej) = ob.submit(with_tif(limit(2, Side::Buy, 100, 25, 2), TimeInForce::Fok));
    assert!(fills.is_empty());
    assert!(rej.is_some());
    assert_eq!(ob.status(2), Some(OrderStatus::Rejected));
    // 拒单不得扰动簿：maker 单完好
    assert_eq!(ob.best_ask(), Some(Price::new(100)));
    assert_eq!(ob.status(1), Some(OrderStatus::Accepted));
}

#[test]
fn fok_exact_qty_fills_fully() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    let (fills, rej) = ob.submit(with_tif(limit(2, Side::Buy, 100, 10, 2), TimeInForce::Fok));
    assert!(rej.is_none());
    assert_eq!(fills.len(), 1);
    assert_eq!(ob.status(2), Some(OrderStatus::Filled));
}

#[test]
fn fok_empty_book_rejected() {
    let mut ob = OrderBook::new();
    let (fills, rej) = ob.submit(with_tif(limit(1, Side::Buy, 100, 10, 1), TimeInForce::Fok));
    assert!(fills.is_empty());
    assert!(rej.is_some());
}

#[test]
fn post_only_crossing_rejected() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    // 买 post-only 限价 100 会立即成交，违背 maker-only，拒单
    let (fills, rej) = ob.submit(with_post_only(limit(2, Side::Buy, 100, 5, 2)));
    assert!(fills.is_empty());
    assert!(rej.is_some());
    assert_eq!(ob.status(2), Some(OrderStatus::Rejected));
    assert_eq!(ob.status(1), Some(OrderStatus::Accepted));
}

#[test]
fn post_only_non_crossing_rests() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    // 买 post-only 限价 99 不交叉，正常挂簿
    let (fills, rej) = ob.submit(with_post_only(limit(2, Side::Buy, 99, 5, 2)));
    assert!(fills.is_empty());
    assert!(rej.is_none());
    assert_eq!(ob.status(2), Some(OrderStatus::Accepted));
    assert_eq!(ob.best_bid(), Some(Price::new(99)));
}

#[test]
fn post_only_market_rejected() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Sell, 100, 10, 1));
    // 市价单必吃单，与 post-only 语义冲突，直接拒
    let (fills, rej) = ob.submit(with_post_only(market(2, Side::Buy, 5)));
    assert!(fills.is_empty());
    assert!(rej.is_some());
}

#[test]
fn duplicate_client_order_id_is_rejected_without_disturbing_original_order() {
    let mut ob = OrderBook::new();
    ob.submit(limit(1, Side::Buy, 100, 10, 1));

    let (fills, rejection) = ob.submit(limit(1, Side::Sell, 101, 5, 2));

    assert!(fills.is_empty());
    assert_eq!(
        rejection
            .expect("duplicate client order ID must be rejected")
            .reason,
        "duplicate client order id"
    );
    assert_eq!(ob.best_bid(), Some(Price::new(100)));
    assert!(
        ob.cancel(1),
        "the original resting order must remain cancelable"
    );
}

#[test]
fn limit_order_without_price_is_rejected_instead_of_panicking() {
    let mut ob = OrderBook::new();
    let mut order = limit(1, Side::Buy, 100, 10, 1);
    order.price = None;

    let (fills, rejection) = ob.submit(order);

    assert!(fills.is_empty());
    assert_eq!(
        rejection
            .expect("limit order without a price must be rejected")
            .reason,
        "limit order requires price"
    );
    assert_eq!(ob.status(1), Some(OrderStatus::Rejected));
}

#[test]
fn market_order_with_price_is_rejected() {
    let mut ob = OrderBook::new();
    let mut order = market(1, Side::Buy, 10);
    order.price = Some(Price::new(100));

    let (fills, rejection) = ob.submit(order);

    assert!(fills.is_empty());
    assert_eq!(
        rejection
            .expect("market order with a price must be rejected")
            .reason,
        "market order must not carry price"
    );
    assert_eq!(ob.status(1), Some(OrderStatus::Rejected));
}
