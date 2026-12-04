# Alloy 架构

## 1. 三条不可偏离的约束

写在最前面，因为后面所有设计都是被它们逼出来的。

### 1.1 子集仿真 + 覆盖度报告

不追求把整个 `net.minecraft` 复刻一遍。未实现的方法必须抛
`UnsupportedApiException` 并登记到 `CoverageReport.GLOBAL`，**不许静默返回 null**。

理由：模组作者看到的应该是「这个 API 还没做」，而不是「跑起来了但行为莫名其妙」。
静默返回 null 会把错误推到很远的地方才爆，排查成本高一个数量级。

### 1.2 只改引用，不改类名

`net/minecraft/**` → `dev/alloy/mc/**` 前缀平移。类结构、字段名、方法签名都不动。

### 1.3 常量池下标稳定

重映射只改 `CONSTANT_Utf8` 的内容，**不增删常量池条目**。

这条是整套方案的地基：因为下标不变，`Code`、`StackMapTable` 等属性可以原样搬运，
不需要重新解析字节码。代价是不能新增常量，所以只能做重映射、不能做语义改写。

## 2. 字节码重映射

`java/compat-core/.../ClassFile.java` 自己解析 class 文件，不依赖 ASM。

重映射必须覆盖的五个地方（漏一个就是 `NoClassDefFoundError` 或注解静默失效）：

1. `CONSTANT_Class.name_index`
2. `CONSTANT_NameAndType.descriptor_index`
3. 字段 / 方法的 `descriptor_index` ← **两个来源都要改**
4. `RuntimeVisibleAnnotations` 的 `type_index`、`Foo.class`(tag `c`)、
   枚举(tag `e`)、嵌套注解(tag `@`)、数组(tag `[`)
5. `Outer$Inner` 必须单独一条映射（`ServerLifecycleEvents$ServerStarting` 踩过）

第 4 条最阴：注解类型没重映射时 JVM **不报错，直接丢掉注解**，
于是 `@SubscribeEvent` 看起来注册了但永远不触发。

**桩 jar 是反推出来的**：`MakeStubJar` 从 `compat-core` 的实现类反射生成
`net/minecraft/**` 桩，所以桩和实现不可能漂移。模组对着桩编译，运行时链接到实现。

## 3. 事件桥

三套加载器的事件 API 形态完全不同，做法是都扇出到同一个内部总线：

| 加载器 | 注册方式 | 桥接做法 |
|---|---|---|
| Forge / NeoForge | `IEventBus.register(obj)` + `@SubscribeEvent` | 反射扫注解，沿继承链 |
| Fabric | `ServerLifecycleEvents.X.register(cb)` | `java.lang.reflect.Proxy` 聚合回调 |

`EventBridge.fireServerStarting` / `fireServerStarted` / `countListeners` 三条通道扇出。

`IEventBus` **必须是 interface** —— 字节码里是 `INVOKEINTERFACE`，
写成 class 会 `VerifyError`。

## 4. 协议要点（26.2）

全部用官方 server jar 的 `javap` 核对过，不是猜的。

### 4.1 登录

```
clientbound/login_compression (0x03)  ← 必须走「未压缩帧」
clientbound/login_finished    (0x02)  ← 之后的帧才压缩
```

`login_finished` 在 26.2 多了一个字段：

```
UUID(16) + name(string≤16) + properties(varint=0) + sessionId(UUID,16)
```

`sessionId` 是**服务端进程级随机 UUID**（`ServerConnectionListener.getSessionId()`
懒初始化 `UUID.randomUUID()` 后缓存），一次生成、所有登录复用。
少了它客户端直接报「无法解码 login_finished」。

### 4.2 play 阶段 `login`

字段序尾部是 `... commonPlayerSpawnInfo → onlineMode → enforcesSecureChat`。
两者都是 false 时字节相同（都是 `0x00`），所以顺序写反了不会立刻炸 —— 但语义是错的。

`commonPlayerSpawnInfo.dimensionType` 是 `ByteBufCodecs.holderRegistry(...)` = **VarInt 注册表 id**，
`dimension` 是 `writeResourceKey` = **String**。

### 4.3 区块

```
section = i16 非空气数 | i16 流体数 | 方块调色板容器 | 生物群系调色板容器

调色板容器（PalettedContainer$Data.write）
  u8    bits
  bits == 0 → VarInt 单值（没有 long 数组）
  bits  > 0 → VarInt 调色板长度 + 每项 VarInt + long 数组（**无长度前缀**）
```

不是「i16 + 2 字节保留」——那两个字节是流体计数，写成 0 只是碰巧对。

★ long 数组用 `writeFixedSizeLongArray`，个数由 `bits` 和容量算出来，**不能**写成
「VarInt 个数 + long 数组」。多写一个 VarInt 会让客户端把长度当成第一个 long 的低位，
整段错位（症状：`IndexOutOfBoundsException: readerIndex(2245) + length(2) exceeds writerIndex(2246)`
落在 `LevelChunkSection.read`）。

下发必须是三段式（对齐 `PlayerChunkSender.sendNextChunks`）：

```
chunk_batch_start → N × level_chunk_with_light → chunk_batch_finished(N)
```

客户端靠 `finished` 里的数量回算「每 tick 想要多少区块」。少了这两个包，
它会一直以为地形没发完。

★ 区块 + 传送之后还要补一发 `game_event(LEVEL_CHUNKS_LOAD_START = 13, 0.0)`。
客户端 `LevelLoadTracker` 是三段状态机：

```
WaitingForServer --(game_event 13)--> WaitingForPlayerChunk --(玩家区块渲染完)--> ClientLevelReady
```

少了这个包，状态机停在第一段，**永远卡在「加载地形」界面**（不报错，日志里
只有一堆 `client_tick_end`）。原版是在 `ServerPlayer` 发完首批区块后补的。

### 4.4 光照

- 26 层掩码 = 段数 24 + 世界下方 1 + 世界上方 1
- 天空光：先按列垂直铺到底，再六邻 BFS 横向泛洪
- **衰减是 `1 + opacity`**，不是 `max(1, opacity)`
- `BitSet.toLongArray()` 会裁掉尾部全 0 的 long，所以掩码不能补齐

**光照是跨区块的**：算一个区块时会向四周多看一格（`compute_sky_light_region(pad = 1)`，
18×18 采样区），算完只留中心 16×16 —— 原版也是这么做的。否则区块边界会出现一条硬边：
隔壁的光进不来。

外扩的代价被两处优化抵掉了（release 实测 2.06 → 2.19 ms/块，+6%）：

- 先记下每列最高的不透光方块，BFS 播种时跳过它上面那一整段（超平坦世界里省掉 96% 的格子）；
- 只有「被改动波及」的区块才逐方块查改动表，其余走纯函数生成（见 §7）。

「被波及」由 `chunks_affected_by(pos)` 给出：自己 + 贴边时的邻居。
两个方向取**笛卡尔积**，所以区块角上的改动会牵连到**斜邻居** —— 它的 18×18 采样区
在角上正好盖住那一格。只记四个正交邻居会漏，边界上就会留下一条不跟着变的光。

### 4.5 实体类型不在配置阶段下发

配置阶段只发 29 个注册表，**里面没有 `minecraft:entity_type`** ——
客户端用的是内置表。所以 `add_entity` 里的类型 id 必须和官方
`BuiltInRegistries.ENTITY_TYPE` 一致（`minecraft:player` = 156），
不能自己编号。

### 4.6 角度与位移压缩

```
角度 → 1 字节：(byte)(deg * 256 / 360)      ← 回绕，不是饱和
位移 → i16：  (short)(d * 4096)             ← 同样回绕
```

Rust 里 `as i8` / `as i16` 是**饱和**转换，180° 会被压成 127 而不是 `0x80`。
必须先在 `i32` 里截断再窄化。

## 5. 网络层并发模型

每个连接一个线程，**没有独立的写线程**：

```
loop {
    排空自己的 mpsc 收件箱（别的玩家发来的同步包）
    read_packet()          ← 50ms 读超时
    ...
}
```

好处：同一个 `TcpStream` 只有一个写者，不会出现两帧交错。
代价：广播是「投递到别人收件箱」，对端要等它自己下一轮循环才发出去（≤50ms 延迟，
玩家移动同步完全够用）。

收件箱满了（对端消费不过来）就丢包，不阻塞 —— 服务端不能被一个慢客户端拖住。

## 6. 区块缓存

`ChunkPos → Arc<Vec<u8>>`，上限 4096 块，超了整体清空。

生成 + 编码一个区块约 1.5 ms；一个玩家进服要 25～81 个。缓存命中后只剩一次
`clone`（微秒级）。实测第二个玩家进服 77 ms → 7 ms。

没上 LRU 是因为超平坦世界重算很便宜，LRU 的复杂度不值当。

世界变成可写之后，失效逻辑很简单：改一个方块 → `invalidate_chunk(该方块所在区块)`。
缓存里存的是编码后的字节，所以必须丢掉重编；不能像原版那样原地打补丁。

## 7. 可写世界

`FlatWorld` 保持不可变（它是纯函数：坐标 → 方块），改动放在 `WorldStore` 的稀疏表里：

```rust
pub struct WorldStore {
    base: FlatWorld,
    overrides: RwLock<HashMap<BlockPos, Option<u32>>>,  // None = 挖空
}
```

查询先问 `overrides` 再问 `base`。区块生成走 `generate_chunk_with(pos, |p| store.block_at(p))`，
**生成逻辑只有一份** —— 改不改方块都走同一个函数，不存在「改过的区块长得不一样」这种分叉。

两个副作用要记住：

- **heightmap 必须逐列扫描**。以前直接填 `surface_y`，一旦地表被挖开就是错的。
- **光照是跨区块的**，所以改一个方块可能波及 1～4 个区块（自己 / 贴边的邻居 / 角上的斜邻居）。
  三处必须用同一份名单（`alloy_world::chunks_affected_by`）：
  区块缓存失效、脏区块标记、改完补发的 `light_update`。
  仍然存在的限制：只外扩**一格**，所以「邻居靠边那一列自己也是横向照亮的」看不见，
  那一条边界会偏暗 —— 彻底正确需要沿六邻做跨区块 BFS 增量更新。

## 8. 放置方块

`use_item_on` 里**没有物品信息** —— 只有「点了哪个方块、哪个面、哪只手」。
所以服务端必须自己维护一份快捷栏镜像（`alloy-net::Hotbar`，9 格 + 选中槽位）：

| 客户端包 | 作用 |
|---|---|
| `set_carried_item` (0x35) | 切快捷栏槽位，只有一个 `short` |
| `set_creative_mode_slot` (0x38) | 创造模式改物品，`short` 槽位 + `ItemStack` |
| `use_item_on` (0x42) | 右击方块 |

> 服务端方向的 id 表**没有** bundle 分隔符，和客户端方向不对称 ——
> 别拿「两个方向一起 +1」去改，会正好改错一半。

创造模式的槽位号用的是 `InventoryMenu` 下标：`36..=44` 才是快捷栏 `0..=8`。
直接把 36 当 0 用会写错格子。

物品 → 方块状态的映射来自 `generated_items.rs`（1054 个 `BlockItem`），
新方块落在「被点击方块 + 被点击面」上，且只有目标格是空气时才放得下。

发物品用的是 `set_player_inventory`（0x6C，单槽）而不是 `container_set_content`
（0x12，整份）—— 后者要按 `InventoryMenu` 的 46 格布局整份重发，布局记错客户端背包就全乱。

`ItemStack` 的线上格式（`ItemStack.createOptionalStreamCodec` 反汇编）：
`count(VarInt) | item(VarInt) | added(VarInt) | removed(VarInt)`，`count == 0` 即空。
后两个是 `DataComponentPatch` 的条目数；我们只发裸物品，所以是两个 0。
**带组件的物品（附魔书等）一律当空** —— 不猜组件内容。

## 9. 数据来源

| 数据 | 来源 | 工具 |
|---|---|---|
| 包 id 表 | 官方 server jar | `tools/protocol-probe/extract-packets.mjs` |
| 包字段序 | `javap -c` 看 `StreamCodec.composite` 参数序 | `tools/protocol-probe/inspect-packet.mjs` |
| 方块状态 | 跑 `Bootstrap.bootStrap()` 后遍历 `BuiltInRegistries.BLOCK` | `tools/mcdata/DumpBlocks.java` |
| 物品 + 物品→方块 | 同上，遍历 `ITEM`，`BlockItem.getBlock().defaultBlockState()` | `tools/mcdata/DumpItems.java` |
| 实体类型 | 同上，遍历 `ENTITY_TYPE` | `tools/mcdata/DumpEntityTypes.java` |
| 注册表内容 | 抓官方服务端的配置阶段帧 | `tools/protocol-probe/dump-registries.mjs` |

注意：官方 26.2 的 `version.json` 不再提供 `client_mappings` / `server_mappings`，
也不提供 `protocolVersion`（要自己从握手/状态里确认）。但类名**没混淆**，
所以 `javap` 依然是最快的 oracle。

`server.jar` 是 bundler 结构，真正的服务端在
`META-INF/versions/26.2/server-26.2.jar` 里，解包时要多剥一层。
