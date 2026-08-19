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

## 学习点（先看问题自己答，再对答案）

1. `match_against` 为什么需要 `&mut self`？Rust 的借用检查在这里防了什么错？

   **答案**：撮合要同时改三处状态——对面队列里的订单、价位的 `live_qty`、以及 `orders` 台账（把 maker 单标 Filled / 更新 remaining）。`&mut self` 是独占借用：撮合进行期间不存在任何其他指向簿的引用，静态排除了"一边撮合一边被读/被改"产生的撕裂状态（比如队列已扣单但台账还是 Resting）。借用检查器把这类数据竞争在编译期变成了类型错误，而不是运行期偶发 bug。

2. 为什么 `PriceLevel` 里同时存 `queue` 和 `live_qty`？只留一个行不行？

   **答案**：职责不同：`queue` 保存每笔订单的顺序和各自数量，是撮合必需的；`live_qty` 是缓存的聚合值。只留 queue 也能算（求和），但每次查 depth/best 都要扫整个队列，O(n)。维护缓存的代价是 submit/撮合/cancel 每个变更点都必须同步扣减——这正是最容易失灵的不变量，所以靠测试钉住（`resting_orders_form_spread`、`cancel_resting_order` 都在间接验证它）。"空间换时间 + 不变量靠测试保证"是系统代码的常见权衡。

3. `book.levels.remove(&price)` 之后又 `insert` 回去，这段在避免什么借用冲突？

   **答案**：如果不取出，`level` 是从 `book`（即 `self` 的一个字段）借来的 `&mut` 引用；循环体内既要用 `front_mut()` 的可变借用改队首，又要调 `self.orders.insert(...)` 更新台账，两个可变借用重叠，编译器直接拒绝。`remove` 把数据取出为局部拥有的值后，对 `level` 的修改不再牵连 `book`，冲突消失；循环结束按 queue 是否为空决定是否放回——恰好完全成交的价位直接不放回，空价位自动清除。一举两得：既过了借用检查，又顺带维护了"簿里没有空价位"的不变量。

4. 如果要支持多线程读 depth、单线程写订单，结构要怎么改？（Arc<RwLock<>>？分片？）

   **答案**：最小改动：`Arc<RwLock<OrderBook>>`，读者取读锁、写者取写锁；缺点是读者会被写者阻塞，高频行情下读延迟抖动。更好的形态是快照发布：写线程每次变更后把不可变快照包进 `Arc` 发布出去，读者直接拿最新 `Arc`，无锁、零争用，代价是读到的数据滞后一拍——真实行情系统普遍是这个形状（SPSC/MPSC + snapshot）。面试时先答 RwLock（正确且简单），再答快照（懂行的答案），并说清取舍。

## 扩展 TODO（我自己的迭代任务）

- [x] Price/Quantity/TimestampNs 从别名升级为 newtype（类型级防单位混传）
- [ ] 加 IOC / FOK / post-only 订单类型（Nautilus Trader 的 Features 列表可当需求清单）
- [ ] 用 criterion 做基准：单次 submit 延迟、10 万单吞吐
- [ ] cancel 改为 O(1)：维护 order id → 价位 的反向索引
- [ ] 第 2 个月：把簿升级成事件驱动撮合引擎（独立仓库 matching-engine-rs）

## 状态

练习项目，初始骨架搭建于 2026-08；后续迭代提交见 git 历史。
