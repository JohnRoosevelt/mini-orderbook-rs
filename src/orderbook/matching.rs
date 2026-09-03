//! 订单簿写操作状态机：submit 预检、撮合、挂簿、撤单。
//! 与 `super` 的只读查询对称——这里掌握簿的全部可变权力。
//! 同价队列是侵入式双向链表，成交/撤单出队均为 O(1) 指针操作。

use super::{NodeId, OrderBook, OrderState};
use crate::types::{
    Fill, Order, OrderStatus, OrderType, Price, Quantity, Reject, Side, TimeInForce,
};

/// 提交订单，订单生命周期的入口：预检 -> 撮合 -> 挂簿。
/// 返回（成交列表, 拒单原因）互斥：被拒则不产生任何成交。
pub fn submit(ob: &mut OrderBook, order: Order) -> (Vec<Fill>, Option<Reject>) {
    // 客户订单号是台账主键。重复提交不能覆盖已挂簿订单的反向索引，
    // 因此只返回拒单回报，不写入台账。
    if ob.orders.contains_key(&order.client_order_id) {
        return reject_untracked(order.client_order_id, "duplicate client order id");
    }

    // 预检 1：零量直接拒单。真实系统这里是一整排检查
    // （tick 对齐、限额、会话状态等），台账同步记 Rejected。
    if order.qty.get() == 0 {
        return reject(ob, order.client_order_id, "zero quantity");
    }

    // 订单类型与价格字段必须匹配。公共 Order 目前允许构造非法组合，
    // 所以边界处返回拒单，而不是在限价分支 panic 或忽略市价单价格。
    match (order.order_type, order.price) {
        (OrderType::Limit, None) => {
            return reject(ob, order.client_order_id, "limit order requires price")
        }
        (OrderType::Market, Some(_)) => {
            return reject(
                ob,
                order.client_order_id,
                "market order must not carry price",
            )
        }
        _ => {}
    }

    match order.order_type {
        // 市价单路径：只吃单、绝不挂簿。
        OrderType::Market => {
            // 预检 2：对面空簿拒单——没有可吃量的市价单不能进场。
            if crossable_levels(ob, order.side, None).is_empty() {
                return reject(ob, order.client_order_id, "market order against empty book");
            }
            // 预检 3：post-only 必须不吃单，市价单必吃，直接拒。
            if order.post_only {
                return reject(ob, order.client_order_id, "post-only market order");
            }
            // 预检 4：FOK 要求整单立即可成。
            if order.tif == TimeInForce::Fok && available_qty(ob, order.side, None) < order.qty {
                return reject(ob, order.client_order_id, "FOK cannot fill fully");
            }
            // limit=None 撮合：不限价，按对面最优价顺序吃。
            let (fills, remaining) =
                match_against(ob, order.side, order.client_order_id, None, order.qty);
            // 市价单剩余量作废、绝不挂簿（不做 partial-market 挂单）。
            let status = if remaining.get() == 0 {
                OrderStatus::Filled
            } else {
                OrderStatus::PartiallyFilled
            };
            ob.orders
                .insert(order.client_order_id, OrderState::Terminal(status));
            (fills, None)
        }
        // 限价单路径：限价内吃单，剩余量处理由 tif/post_only 决定。
        OrderType::Limit => {
            // 已在入口校验过 `Limit` 必带价格。
            let limit = order.price.expect("validated limit order has a price");
            // 预检 3：post-only 不得与簿交叉——会立即成交就违背 maker-only。
            if order.post_only && !crossable_levels(ob, order.side, Some(limit)).is_empty() {
                return reject(ob, order.client_order_id, "post-only would cross book");
            }
            // 预检 4：FOK 要求整单立即可成，否则整单拒掉（不允许部分成交）。
            if order.tif == TimeInForce::Fok
                && available_qty(ob, order.side, Some(limit)) < order.qty
            {
                return reject(ob, order.client_order_id, "FOK cannot fill fully");
            }
            // 撮合：只吃限价内可成交的价位。
            let (fills, remaining) = match_against(
                ob,
                order.side,
                order.client_order_id,
                Some(limit),
                order.qty,
            );
            if remaining.get() == 0 {
                // 完全成交：台账直接进终态，不挂簿。
                ob.orders.insert(
                    order.client_order_id,
                    OrderState::Terminal(OrderStatus::Filled),
                );
                (fills, None)
            } else if order.tif == TimeInForce::Ioc {
                // IOC：剩余量作废撤销、绝不挂簿（零成交时即"立即取消"）。
                ob.orders.insert(
                    order.client_order_id,
                    OrderState::Terminal(OrderStatus::PartiallyFilled),
                );
                (fills, None)
            } else {
                // GTC：未成交/部分成交：剩余量挂簿，并在台账登记 Resting。
                // 挂簿返回的节点下标存入台账——Resting 从此就是反向索引：
                // 簿与台账是同一状态的两份投影，这里必须同步一致。
                let node = rest(ob, order.side, order.client_order_id, limit, remaining);
                ob.orders.insert(
                    order.client_order_id,
                    OrderState::Resting {
                        side: order.side,
                        price: limit,
                        node,
                    },
                );
                (fills, None)
            }
        }
    }
}

/// 撤单。仅对仍挂在簿上的订单有效，返回是否成功。
/// 全程 O(1)：台账定侧 → 反向索引直接拿价位与节点 → 链表 O(1) 摘除 → 台账终态。
/// 不再扫簿——这是侵入式链表 + 反向索引的完整收益。
pub fn cancel(ob: &mut OrderBook, client_order_id: u64) -> bool {
    // 1. 查台账：只有 Resting 可撤；终态（已成交/已拒/已撤/未知）一律 false——
    //    即状态机"终态无出口"，重复撤单因此天然失败。
    //    Resting 自带 side/price/node，撤单所需的一切都在这一跳里。
    let Some(OrderState::Resting { side, price, node }) = ob.orders.remove(&client_order_id) else {
        return false;
    };
    // 2. 用 side 选簿，直接到价位摘节点：改两个指针 + 扣 live_qty +
    //    空价位清理 + 归还槽位，全在 unlink 内完成。
    let book = match side {
        Side::Buy => &mut ob.bids,
        Side::Sell => &mut ob.asks,
    };
    book.unlink(price, node);
    // 3. 台账进终态 Canceled（remove 出来的条目重新插入为终态）。
    ob.orders
        .insert(client_order_id, OrderState::Terminal(OrderStatus::Canceled));
    true
}

/// 把订单（或其剩余量）挂进簿中，成为 resting 单，返回节点下标。
///
/// 调用时机：limit 单撮合后仍有剩余量（或完全没成交）时由 `submit` 调用。
/// 步骤：arena 分配节点 → 价位"有则取、无则建" → O(1) 接链尾（FIFO 时间优先）
/// → 同步累加 live_qty。返回的下标将存入台账成为反向索引。
fn rest(ob: &mut OrderBook, side: Side, id: u64, price: Price, qty: Quantity) -> NodeId {
    let book = match side {
        Side::Buy => &mut ob.bids,
        Side::Sell => &mut ob.asks,
    };
    book.rest_order(price, id, qty)
}

/// 统一拒单：台账记 Rejected，返回（无成交, 拒单原因）。
fn reject(ob: &mut OrderBook, order_id: u64, reason: &str) -> (Vec<Fill>, Option<Reject>) {
    ob.orders
        .insert(order_id, OrderState::Terminal(OrderStatus::Rejected));
    (
        vec![],
        Some(Reject {
            order_id,
            reason: reason.into(),
        }),
    )
}

/// 对重复订单号等不可写台账的情况返回拒单。
fn reject_untracked(order_id: u64, reason: &str) -> (Vec<Fill>, Option<Reject>) {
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
fn crossable_levels(ob: &OrderBook, side: Side, limit: Option<Price>) -> Vec<Price> {
    let book = match side {
        Side::Buy => &ob.asks,
        Side::Sell => &ob.bids,
    };
    match (side, limit) {
        (Side::Buy, Some(l)) => book.levels.range(..=l).map(|(&p, _)| p).collect(),
        (Side::Sell, Some(l)) => book.levels.range(l..).map(|(&p, _)| p).rev().collect(),
        (Side::Buy, None) => book.levels.range(..).map(|(&p, _)| p).collect(),
        (Side::Sell, None) => book.levels.range(..).map(|(&p, _)| p).rev().collect(),
    }
}

/// 限价内可成交总量 = 各非空价位 live_qty 之和（FOK 预检查用）。
fn available_qty(ob: &OrderBook, side: Side, limit: Option<Price>) -> Quantity {
    let book = match side {
        Side::Buy => &ob.asks,
        Side::Sell => &ob.bids,
    };
    let total: u64 = crossable_levels(ob, side, limit)
        .iter()
        .filter_map(|p| book.levels.get(p))
        .filter(|lv| lv.live_qty.get() > 0)
        .map(|lv| lv.live_qty.get())
        .sum();
    Quantity::new(total)
}

/// 以 aggressor 身份吃对面挂单。limit=None 表示市价（不限价）。
fn match_against(
    ob: &mut OrderBook,
    side: Side,
    aggressor_id: u64,
    limit: Option<Price>,
    mut qty: Quantity,
) -> (Vec<Fill>, Quantity) {
    let mut fills = Vec::new();

    // 可成交价位在不可变借用块内圈出（块结束后借用归还），
    // 下面取 book 的可变借用才不会冲突（借用分段的同款思路）。
    let prices_to_visit: Vec<Price> = {
        let book = match side {
            Side::Buy => &ob.asks,
            Side::Sell => &ob.bids,
        };
        crossable_levels(ob, side, limit)
            .into_iter()
            .filter(|p| book.levels.get(p).is_some_and(|lv| lv.live_qty.get() > 0))
            .collect()
    };
    let book = match side {
        Side::Buy => &mut ob.asks,
        Side::Sell => &mut ob.bids,
    };

    // ---- 执行阶段：按收集顺序逐价位吃单 ----
    for price in prices_to_visit {
        if qty.get() == 0 {
            break; // aggressor 已吃完，提前结束
        }
        // 在同一价位内按 FIFO 从链头逐笔吃单
        while qty.get() > 0 {
            let Some(head) = book.levels.get(&price).and_then(|lv| lv.head) else {
                break;
            };
            // 节点上的 qty 是剩余量唯一事实源
            let head_qty = book.arena.get(head).qty;
            // 成交量 = 双方剩余量的较小者
            let traded = Quantity::new(qty.get().min(head_qty.get()));
            let new_qty = Quantity::new(head_qty.get() - traded.get());
            book.arena.get_mut(head).qty = new_qty;
            // 同步扣减价位聚合缓存（不变量：live_qty = 链上节点 qty 之和）；
            // 完全成交时随后 unlink 按节点 qty（已为 0）再扣，不重复。
            if let Some(lv) = book.levels.get_mut(&price) {
                lv.live_qty = Quantity::new(lv.live_qty.get() - traded.get());
            }
            qty = Quantity::new(qty.get() - traded.get());
            let resting_id = book.arena.get(head).id;
            let filled = new_qty.get() == 0;
            // 成交回报：成交价取挂单方价位（price priority 的体现）
            fills.push(Fill {
                aggressor_id,
                resting_id,
                price,
                qty: traded,
            });
            if filled {
                // maker 单完全成交：扣成 0 后 O(1) 摘除，台账直接进终态
                book.unlink(price, head);
                ob.orders
                    .insert(resting_id, OrderState::Terminal(OrderStatus::Filled));
            }
            // 部分成交无需动台账：剩余量的唯一事实源是节点上的 qty，
            // Resting 台账只存定位信息（side/price/node），天然不腐化。
        }
    }
    (fills, qty)
}
