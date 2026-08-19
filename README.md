# mini-orderbook-rs

极简限价订单簿（limit order book），交易系统学习路线的第一个练习项目。
实现 price-time priority 撮合、limit/market 订单、撤单、best bid/ask、spread、depth，全部带单元测试。

## 运行

```bash
cargo test        # 跑全部单元测试
cargo build       # 编译
```

## 设计要点（面试能讲清楚这些才算过关）

- **价格 newtype**：`Price(u64)` 而非裸 `u64` 或透明别名——单位混传（数量当价格、毫秒当纳秒）直接编译失败；
  内部仍是最小 tick 整数表示，避免浮点误差——真实撮合系统的通用做法。
- **BTreeMap<Price, PriceLevel>**：价格天然有序，买侧取 `next_back()`、卖侧取 `next()` 即得最优价。
- **VecDeque 做时间队列**：同价位先进先出，即 price-time priority 的"时间优先"。
- **吃单逻辑**：aggressor 按限价过滤可成交价位（买只吃 ≤ 限价的卖单），成交价取**挂单方**价格。
- **市价单保护**：对面空簿直接拒单（练习版；真实系统还会有 max-tick 保护等）。

## 学习点（边读代码边问自己）

1. `match_against` 为什么需要 `&mut self`？Rust 的借用检查在这里防了什么错？
2. 为什么 `PriceLevel` 里同时存 `queue` 和 `live_qty`？只留一个行不行？
3. `book.levels.remove(&price)` 之后又 `insert` 回去，这段在避免什么借用冲突？
   （提示：NLL 借用规则下，`front_mut()` 的可变借用未结束时不能再碰 `book`。）
4. 如果要支持多线程读 depth、单线程写订单，结构要怎么改？（Arc<RwLock<>>？分片？）

## 扩展 TODO（我自己的迭代任务）

- [x] Price/Quantity/TimestampNs 从别名升级为 newtype（类型级防单位混传）
- [ ] 加 IOC / FOK / post-only 订单类型（Nautilus Trader 的 Features 列表可当需求清单）
- [ ] 用 criterion 做基准：单次 submit 延迟、10 万单吞吐
- [ ] cancel 改为 O(1)：维护 order id → 价位 的反向索引
- [ ] 第 2 个月：把簿升级成事件驱动撮合引擎（独立仓库 matching-engine-rs）

## 状态

练习项目，初始骨架搭建于 2026-08；后续迭代提交见 git 历史。
