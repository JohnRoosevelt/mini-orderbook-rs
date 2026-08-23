//! Criterion 基准：订单簿四条热路径的可汇报数字。运行：cargo bench
//! 结果存 target/criterion/，跨版本自动对比回归。
//!
//! 覆盖：
//! - 挂单延迟（空簿首笔 / 已有价位追加）
//! - 撮合吞吐（激进单穿越多个价位）
//! - 撤单延迟（反向索引 + 侵入式链表摘除，重构后的明星路径）
//! - 行情读取（best/spread / 全量 depth）

use criterion::{black_box, criterion_group, criterion_main, BatchSize, Criterion, Throughput};
use mini_orderbook::*;

/// 每侧价位数（best_bid=1000、best_ask=1001）。
const LEVELS: u64 = 50;
const QTY_PER_LEVEL: u64 = 10;
/// 撮合基准：一笔激进单穿越的卖侧价位数。
const CROSS_LEVELS: u64 = 10;

fn limit(id: u64, side: Side, price: u64, qty: u64) -> Order {
    Order {
        client_order_id: id,
        side,
        order_type: OrderType::Limit,
        price: Some(Price::new(price)),
        qty: Quantity::new(qty),
        tif: TimeInForce::Gtc,
        post_only: false,
        ts: TimestampNs::new(id),
    }
}

/// 双侧各 LEVELS 个价位的簿；返回簿与买单 id 列表
/// （id 顺序 = 提交顺序 = 买价升序，最后一个即 best bid）。
fn deep_book() -> (OrderBook, Vec<u64>) {
    let mut ob = OrderBook::new();
    let mut bid_ids = Vec::new();
    let mut next_id = 1u64;
    for i in 0..LEVELS {
        let bid = 1000 - LEVELS + 1 + i; // 951..=1000
        let ask = 1001 + i; // 1001..=1050
        ob.submit(limit(next_id, Side::Buy, bid, QTY_PER_LEVEL));
        bid_ids.push(next_id);
        next_id += 1;
        ob.submit(limit(next_id, Side::Sell, ask, QTY_PER_LEVEL));
        next_id += 1;
    }
    (ob, bid_ids)
}

fn bench_submit(c: &mut Criterion) {
    // 空簿挂单：arena 节点分配 + BTreeMap 插入 + 链表追加，全冷路径。
    c.bench_function("submit_resting_empty_book", |b| {
        b.iter_batched(
            OrderBook::new,
            |mut ob| ob.submit(limit(1, Side::Buy, 100, QTY_PER_LEVEL)),
            BatchSize::SmallInput,
        )
    });

    // 已有中间价位追加：BTreeMap 定位 + O(1) 链尾追加。
    c.bench_function("submit_resting_existing_level", |b| {
        b.iter_batched(
            || deep_book().0,
            |mut ob| ob.submit(limit(99_999, Side::Buy, 975, QTY_PER_LEVEL)),
            BatchSize::SmallInput,
        )
    });
}

fn bench_matching(c: &mut Criterion) {
    // 一笔激进买单穿越 10 个卖侧价位：撮合核心吞吐路径。
    c.bench_function("match_cross_10_levels", |b| {
        b.iter_batched(
            || deep_book().0,
            |mut ob| {
                ob.submit(limit(
                    99_999,
                    Side::Buy,
                    1000 + CROSS_LEVELS, // 限价足够穿越 1001..=1010
                    CROSS_LEVELS * QTY_PER_LEVEL,
                ))
            },
            BatchSize::SmallInput,
        )
    });
}

fn bench_cancel(c: &mut Criterion) {
    // 撤 best bid：台账反向索引定位 + 侵入式链表 O(1) 摘除。
    c.bench_function("cancel_best_bid", |b| {
        b.iter_batched(
            deep_book,
            |(mut ob, bid_ids)| {
                let id = *bid_ids.last().unwrap();
                ob.cancel(id)
            },
            BatchSize::SmallInput,
        )
    });
}

fn bench_reads(c: &mut Criterion) {
    // 行情读取热路径：极值 + spread。
    c.bench_function("read_best_and_spread", |b| {
        b.iter_batched(
            || deep_book().0,
            |ob| {
                black_box((ob.best_bid(), ob.best_ask(), ob.spread()));
            },
            BatchSize::SmallInput,
        )
    });

    // 全量 depth 快照（50 价位）：行情推送的读取成本。
    c.bench_function("read_depth_50_levels", |b| {
        b.iter_batched(
            || deep_book().0,
            |ob| {
                black_box(ob.depth(Side::Buy));
            },
            BatchSize::SmallInput,
        )
    });
}

fn bench_throughput(c: &mut Criterion) {
    // 批量挂 10 万笔买单（无卖侧、纯挂单路径）：
    // 2000 个价位、每价位 50 笔，HashMap 扩到 10 万条、BTreeMap 加深，
    // 覆盖 rehash 与树增高的真实场景。Throughput::Elements 让 criterion
    // 直接汇报 orders/s。
    const N: u64 = 100_000;
    let mut group = c.benchmark_group("throughput");
    group.throughput(Throughput::Elements(N));
    group.bench_function("submit_resting_100k", |b| {
        b.iter_batched(
            OrderBook::new,
            |mut ob| {
                for i in 0..N {
                    ob.submit(limit(i + 1, Side::Buy, 50_000 + (i % 2000), 1));
                }
            },
            BatchSize::LargeInput,
        )
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_submit,
    bench_matching,
    bench_cancel,
    bench_reads,
    bench_throughput
);
criterion_main!(benches);
