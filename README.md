# mini-orderbook-rs

极简限价订单簿（limit order book），交易系统学习路线的第一个练习项目。
实现 price-time priority 撮合、limit/market 订单、撤单、best bid/ask、spread、depth，全部带单元测试。

## 运行

```bash
cargo test        # 跑全部测试（集成测试在 tests/）
cargo build       # 编译
```

## 模块划分（每个文件一个职责）

```
src/
  types.rs            共享类型词汇表：newtype 单位 / 方向·类型·状态枚举 / 对外消息
  instrument.rs       合约元数据与定点边界换算（见附录 D）
  orderbook.rs        簿的结构（BookSide/PriceLevel/台账）+ 只读查询 + submit/cancel 委托
  orderbook/
    matching.rs       写操作状态机：submit 预检、撮合、挂簿、撤单
tests/                集成测试：只走公共 API，顺带保证接口自足
```

划分原则：类型词汇独立成模块避免循环依赖；orderbook 内"读"与"写"分离——
写操作作为子模块保留对私有字段的访问权，对外仍是 `OrderBook` 一个入口类型
（`submit`/`cancel` 在 `orderbook.rs` 用方法委托保持 API 形状）。

### 模块文件路径：兄弟文件 vs mod.rs（The Rust Book 第 7 章）

Rust 支持两种等价的模块文件布局，编译器对同一模块二选一：

| 风格 | 模块根 | 子模块 | 评价 |
|---|---|---|---|
| **A 兄弟文件（本仓库采用）** | `orderbook.rs` | `orderbook/matching.rs` | 现行标准写法（most idiomatic） |
| B mod.rs（旧写法） | `orderbook/mod.rs` | `orderbook/matching.rs` | 仍受支持 |

选 A 的理由（书原话）：B 的主要缺点是项目里会攒出一堆同名 `mod.rs`，
编辑器并排打开时 tab 全是 mod.rs 分不清谁是谁；而 A 的文件名独一无二、
目录树与模块树一眼对应。硬规则：同一模块不能两种混用（编译报错），
不同模块间混用合法但会让人困惑。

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
- [x] Instrument 元数据 + 定点边界换算（price/qty 人类浮点 ↔ 引擎整数、tick 对齐）
- [x] 加 IOC / FOK / post-only 订单类型（Nautilus Trader 的 Features 列表可当需求清单）
- [ ] 用 criterion 做基准：单次 submit 延迟、10 万单吞吐
- [ ] cancel 改为 O(1)：维护 order id → 价位 的反向索引
- [ ] 第 2 个月：把簿升级成事件驱动撮合引擎（独立仓库 matching-engine-rs）

## 附录 A：订单类型术语表（TIF / 执行属性 / 条件联动）

时间/有效期类（Time in Force）：

| 缩写 | 英文全称 | 中文 | 语义 |
|---|---|---|---|
| IOC | Immediate or Cancel | 立即或取消 | 立即吃对面簿，没吃完的剩余量自动撤掉，绝不挂簿 |
| FOK | Fill or Kill | 全成或全撤 | 要么立刻全部成交，要么整单取消，不允许部分成交 |
| GTC | Good Till Cancel | 直到取消前有效 | 一直挂簿，直到手动撤单（当前实现的默认行为） |
| GTD | Good Till Date | 指定时间前有效 | 挂簿到指定时间，超时自动撤 |
| DAY | Day Order | 当日有效 | 收盘/会话结束自动撤 |

执行属性类：

| 术语 | 中文 | 语义 |
|---|---|---|
| Post-only | 只挂单 / passive-only | 只当 maker 提供流动性；若会立即成交则撤单（或改价），保证不吃单 |
| Reduce-only | 只减仓 | 只允许减少现有持仓，不能开新仓 |
| Iceberg | 冰山单 | 只展示一小部分量在簿上，成交后自动补量 |

条件联动类（Contingency）：

| 缩写 | 英文全称 | 中文 | 语义 |
|---|---|---|---|
| OCO | One Cancels the Other | 连带撤单 | 两单中一单成交，另一单自动撤（典型：止盈+止损挂一对 OCO） |
| OTO | One Triggers the Other | 触发单 | 主单成交后，子单才被激活挂出 |
| OUO | One Updates the Other | 连带更新 | 一单的量/价更新时，另一单同步更新 |

在本仓库的实现落点（`Order.tif` / `Order.post_only`，均有集成测试钉住）：

- **IOC**：`match_against` 后剩余量走 `Terminal(PartiallyFilled)` 作废撤销、绝不挂簿；零成交时同样"立即取消"（不视为拒单）。
- **FOK**：预检 `available_qty(side, limit) >= qty`，够才撮合，不够直接 `Terminal(Rejected)`，不扰动簿。
- **post-only**：预检 `crossable_levels` 为空才放行；会交叉（立即成交）或市价单直接拒。
- **GTC**：默认，剩余量挂簿直到撤单。

## 附录 B：并发通道分类（SPSC / MPSC）

按"生产者/消费者数量"对队列（channel）的分类：

| 缩写 | 英文全称 | 中文 | 特点 |
|---|---|---|---|
| SPSC | Single-Producer Single-Consumer | 单生产-单消费 | 约束最强、能跑得最快：可做成无锁环形缓冲（lock-free ring buffer）；LMAX Disruptor 是低延迟系统的标准形态 |
| MPSC | Multi-Producer Single-Consumer | 多生产-单消费 | 最常见的事件汇聚形状：多个线程往里发，一个核心串行消费，天然避免消费端同步 |
| SPMC | Single-Producer Multi-Consumer | 单生产-多消费 | 少见，一般用"广播/快照发布"实现 |
| MPMC | Multi-Producer Multi-Consumer | 多生产-多消费 | 最通用但同步开销最大 |

为什么这么分：生产/消费端越少，需要协调的并发方越少，锁就可以越少甚至无锁。
所以低延迟系统会刻意把架构切成 SPSC 链路，而不是图省事用一个大 MPMC 队列。

Rust 里的对应物（学习时直接上手摸）：

- `std::sync::mpsc` —— 名字里的 mpsc 即 MPSC（标准库 channel）
- `tokio::sync::mpsc` —— 异步版 MPSC
- `crossbeam-channel` / `flume` —— 第三方库，支持 MPMC，性能更好

对应到本项目：行情采集线程生产快照、撮合线程消费，是一条 SPSC；若风控、监控等多线程发事件、引擎单线程消费，则是 MPSC——
Nautilus Trader 的 message bus 概念上正是"多方发、引擎串行处理"的形状（学习点第 4 题的快照发布方案即 SPMC 的实现方式）。

## 附录 C：newtype 显式进出与整数安全算术（saturating / checked / wrapping）

以 `spread()` 里的 `a.get().saturating_sub(b.get())` 为例，类型链是：

```
a: Price → .get() → u64
b: Price → .get() → u64
u64.saturating_sub(u64) → u64 → Price::new(...) 包回
```

- `.get()` 是给 newtype 自定义的取值方法（`pub const fn get(self) -> u64 { self.0 }`），
  把 `Price` 外壳剥掉拿出裸 `u64`。newtype 不是 `u64` 本身，整数方法它没有，
  必须先 `get()` 才能做算术——正是 newtype"显式进出"的设计，让每处单位换算都看得见。
- `.saturating_sub()` 是 Rust 整数自带的饱和减法：正常相减，结果若小于 0 就停在 0。
  正常行情 ask ≥ bid 得正数；万一数据异常（ask < bid），裸 `a - b` 在 `u64` 上下溢——
  debug 构建 panic，release 构建回绕成天文数字，两种都是事故。

整数算术"安全三兄弟"：

| 方法 | 溢出行为 | 返回 |
|---|---|---|
| `saturating_sub` | 夹到下界/上界 | 普通值 |
| `checked_sub` | 返回 `None` | `Option<u64>` |
| `wrapping_sub` | 回绕 | 普通值 |

选择：练习版选 saturating 是图省事且无害；真实系统更常见用 `checked_sub`
把"ask 必须 ≥ bid"当不变量——那种情况下 0 也不是合法行情，返回 None 说明簿出问题了，应报警。
面试能说出这个区别是加分点。

## 附录 D：定点精度与边界换算（Instrument）

真实交易系统不用浮点存价格/数量，而是把小数约定成整数（定点）：
每个交易对声明精度元数据，进引擎时乘、出引擎时除，撮合/排序/比较全程整数。
浮点连 0.1 都存不精确（0.1+0.2≠0.3），"价格相等"的判断会不稳定——撮合引擎靠比较干活，
偶发错判是致命的；decimal 库正确但慢。整数最快最稳，代价只是边界换算这个约定。

实现：`src/instrument.rs`。`Instrument` 携带 `tick_size`（价格最小变动）与 `qty_step`
（数量最小单位），提供四个边界换算函数（`price_from_human` 等）；
`Price::align_to_tick` 做 tick 对齐（向零截断），未对齐的限价单在真实交易所会被拒单。
换算里浮点转整数用 saturating cast：负数落到 0，不回绕。

对照示例（与 Binance BTCUSDT 同约定，tick=0.01、step=0.00001）：

| 人类表示 | 引擎整数 | 方向 |
|---|---|---|
| 64321.55 USDT | 6_432_155 | price_from_human |
| 6_432_155 | 64321.55 | price_to_human |
| 0.00123 BTC | 123 | qty_from_human |

对照 Nautilus Trader：instrument 的 `price_precision` / `size_precision` 是同族概念，
边界换算由 adapter 完成，引擎内部全程整数——本模块就是这个机制的最小复刻。

## 状态

练习项目，初始骨架搭建于 2026-08；后续迭代提交见 git 历史。
