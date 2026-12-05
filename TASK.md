# Alloy 任务书 · 续接用（写于 2026-12-01 22:56）

> ## 📌 2026-12-05：模组兼容部分单独交接
>
> 原版客户端进服已完全打通；模组相关的现状、根因与待办移到交接文档 `HANDOFF.md`（内部资料，不随仓库发布），
> 接手模组兼容请直接读那一份（含 12 个真实 mod 的逐条失败点、优先级与验收标准）。


> ## ⚠️ 2026-12-02 更新：本文的诊断结论已全部落地
>
> 源码丢失后已按本文重写。§5 的两个修复（`login_finished` 的 sessionId、
> play Login 尾部 `onlineMode → enforcesSecureChat` 顺序）都已实现并有测试覆盖。
>
> **当前状态**（细节见 `README.md` / `ARCHITECTURE.md`）：
>
> | 项 | 当时 | 现在 |
> |---|---|---|
> | Rust 测试 | 108 项 | **227 项** |
> | Java 断言 | 108 项 | 18 项（重写后按能力重组） |
> | `login_finished` | 29 字节，客户端解不开 | **45 字节**（名字 10 字符时），带 sessionId |
> | play Login 尾部顺序 | `secureChat → trailing` | **`onlineMode → enforcesSecureChat`** |
> | 多玩家 | 未做 | ✅ tab / 实体 / 移动 / 离开全通 |
> | 区块下发 | 裸发 | ✅ 原版三段式批次 + 走动流式补发 |
> | 聊天 | 未做 | ✅ 全服广播 + JSON 转义 |
> | 区块缓存 | 无 | ✅ 第二个玩家进服 77ms → 7ms |
> | 世界可写 | 只读 | ✅ 挖掘 + 放置 + `block_update` 广播 |
>
> §8 待办清单的完成情况：1/2/3 ✅，6 ✅，8 ✅，9 ✅；4（实机验证）需要真实客户端；
> 5（注册表自产）、7（真实模组冒烟）见下文说明。
>
> **2026-12-03 追加**：光照改成**跨区块**了 —— 生成时向四周外扩一格
> （`compute_sky_light_region(pad = 1)`），贴边/角上的改动会连带刷新邻居区块，
> 改完立刻补发 `light_update`（0x30）。代价 +6%（release 2.06 → 2.19 ms/块）。
> 剩余限制：只外扩一格，「邻居靠边那一列自己也是横向照亮的」那种情况仍会偏暗。
>
> 下文保留原样，作为问题诊断过程的记录 —— 里面每个结论都是可复现的。

> 本文档面向**全新会话**：读完这一份就能接着干，不需要翻历史记录。
> 上次会话在「修复真实 26.2 客户端连不上」这一步被父目录迁移打断，根因**已经查清并验证**，只差落代码。

---

## 0. 一分钟速览

| 项 | 内容 |
|---|---|
| 项目 | **Alloy** —— Rust 重写的 Minecraft 引擎 + Java 模组兼容层（Fabric / Forge / NeoForge） |
| 目标版本 | **MC 26.2 / protocol 776 / DataVersion 4903 / Java 25** |
| 代码位置 | 旧：`F:\exeliang\rust-mc`（已迁移，现为空壳）→ 新：`F:\luolingy\rust-mc` |
| 当前状态 | Rust 108 测试 + Java 108 测试全绿；进服链路已通；**但真实客户端崩在 `login_finished`** |
| 卡点根因 | 26.2 的登录完成包多了一个 **16 字节 `sessionId`（UUID）**，我们没写 → 客户端解码失败 |
| 下一步 | 见 §5：改 3 个文件 + 2 处测试，约 30 行改动 |

**阅读建议**：只想干活 → 看 §5 + §9；想知道今天怎么一路走过来的 → 看**附录 A**（按阶段记录了每个决定的来龙去脉、踩过的坑、放弃的死胡同）；只想记数字 → 附录 B。

---

## 1. 路径与工具链（重要）

```
项目根        F:\luolingy\rust-mc        ← 迁移后（旧 F:\exeliang\rust-mc 已空）
cargo         F:\cache\cargo\bin          ← 需手动加 PATH
JDK 25        E:\JavaRunTime\jdk25        ← 编译/运行官方服务端都用它
JDK 11        E:\JavaRunTime\jdk11        ← java/ 目录的构建基线（代码只用 Java 11 语法）
官方 26.2 服务端  %TEMP%\mc262\server-26.2.jar（60 MB，已解包到 %TEMP%\mc262\versions\26.2\）
```

构建命令：

```bash
# Rust
export PATH="/f/cache/cargo/bin:$PATH"
cd F:/luolingy/rust-mc/engine && cargo build && cargo test

# Java（纯 javac，无 Gradle）
cd F:/luolingy/rust-mc/java && ./build.sh

# 一键全量（含方块表一致性校验）
cd F:/luolingy/rust-mc && ./build.sh
```

---

## 2. 项目结构

```
engine/                        Rust 工作区
  crates/alloy-core            基础类型（BlockStateId、坐标等）
  crates/alloy-proto           协议编解码（codec / packet / play / generated_packets）
  crates/alloy-net             网络层（connection / server / 帧与压缩）
  crates/alloy-world           世界（registry / light / chunk / generated_blocks）
  crates/alloy-server          服务端主程序
  crates/alloy-jni             JNI 桥（Java ↔ Rust 方块注册回流）
  crates/alloy-probe           抓包/校验工具（连真实服务端抓包，唯一 oracle）

java/
  compat-core/                 兼容层核心（bytecode 重映射、事件总线、注册表、mc 桩实现）
  testbed/                     测试宿主（TestMain + fake-mc 桩 + 三个加载器示例模组）
  build.sh                     纯 javac 构建脚本

tools/
  mcdata/gen-java-blocks.mjs   从 Rust 侧生成 Java 方块表（构建时 --check 防漂移）
  protocol-probe/probe.mjs     从官方 jar 读 protocol/java 版本

TASK.md（本文） ARCHITECTURE.md README.md
```

---

## 3. 三条不可偏离的设计约束

1. **子集仿真 + 覆盖度报告**
   不追求全量 API 仿真。未实现的方法必须抛 `UnsupportedApiException` 并登记到
   `CoverageReport.GLOBAL`，不许静默返回 null。
2. **只改引用不改类名**
   `net/minecraft/**` → `dev/alloy/mc/**` 前缀平移。
3. **常量池下标稳定**
   重映射只改 `CONSTANT_Utf8` 的内容、不增删条目，因此 `Code` 等属性原样搬运。
   也意味着**不能新增常量**，所以只做重映射、不做语义改写。

---

## 4. 当前已验证的能力

- **进服状态机**：Handshake → Status / Login → Configuration → Play，全通
- **压缩层**：先发 `Set Compression(256)` 再发 `Login Success`（顺序不能反）；
  进服流量 3064.1 KiB → 63.7 KiB（2.1%）
- **光照引擎**：天空列 + 六邻 BFS 泛洪，衰减 `1 + opacity`；26 层掩码（段数+2）；
  实测每块「天空光层=17、空=9」
- **区块格式**：1.21.5+ 的 `i16 非空气数 | 2B 保留 | 方块容器 | 生物群系容器`
- **事件桥接**：Forge / NeoForge / Fabric 三套事件 API 各自注册监听器，引擎事件都能命中，
  `eventVersion` 能拿到 `"26.2"`
- **方块回流**：`demo_fabric:ruby_block` / `forge_demo:ruby_block` / `neoforge_demo:ruby_block`
  都能在 Rust 侧反查到（JNI 注册，模组 ID 从 32366 起）
- **注解重映射**：`RuntimeVisibleAnnotations` 的 `type_index` / `Foo.class` / 枚举类型都处理了
  （否则 `@SubscribeEvent` 会被 JVM 静默丢弃）
- **测试基线**：Rust 108 项 + Java 108 项，`./build.sh` 全绿

---

## 5. ★ 核心发现与待落地的修复（最高优先级）

### 5.1 根因：`login_finished` 少了一个 UUID

客户端报：`无法解码packet 'clientbound/minecraft:login_finished'`

**注意**：`login_finished` 是**登录阶段**的 0x02 包（Login Success），**不是** play 阶段的 Login 包。
之前一度怀疑 `write_login_play`，方向错了。

用官方 26.2 服务端抓包对比（`alloy-probe`，玩家 `AlloyProbe`）：

```
真实包 45 字节：
02                                          packet id = 2
8d 45 95 d6 a6 da 36 52 bb 70 e8 b8 62 d6 de 7e   UUID (16B, 离线 UUID v3)
0a "AlloyProbe"                             name
00                                          properties 数量 = 0
1f ed 57 6e 9b 1e 45 89 84 91 69 9a da bc f5 13   ← 额外 16B，UUID v4
```

换玩家 `ProbeTwo` 再抓，尾部同样是 16 字节且第 6 字节是 `0x40`（v4）→ **随机 UUID**。

反汇编官方 server jar 确认（类未混淆）：

```
net.minecraft.network.protocol.login.ClientboundLoginFinishedPacket
  private final com.mojang.authlib.GameProfile gameProfile;
  private final java.util.UUID sessionId;
  STREAM_CODEC = composite(ByteBufCodecs.GAME_PROFILE, UUIDUtil.STREAM_CODEC)

ByteBufCodecs.GAME_PROFILE = composite(UUIDUtil.STREAM_CODEC,
                                       PLAYER_NAME(= stringUtf8(16)),
                                       GAME_PROFILE_PROPERTIES)
```

`sessionId` 的来源（`ServerLoginPacketListenerImpl.startClientVerification`）：
`server.getConnection().getSessionId()` → `ServerConnectionListener.getSessionId()`，
字段 `private volatile UUID sessionId`，为空时懒初始化 `UUID.randomUUID()` 并缓存。
**即：服务端进程级随机 UUID，一次生成、所有登录复用。**

### 5.2 修复清单

**① `engine/crates/alloy-proto/src/packet.rs`** —— `write_login_success` 补第 4 个字段

```rust
pub fn write_login_success(w: &mut Writer, uuid: [u8; 16], name: &str, session_id: [u8; 16]) {
    w.write_varint(ID_LOGIN_SUCCESS);
    w.write_uuid(uuid);
    w.write_string(name);
    w.write_varint(0);          // properties 数组长度 = 0
    w.write_uuid(session_id);   // ★ 26.2 新增：进程级 session id（UUID v4）
}
```

**② 生成 session id**：在 `alloy-proto` 里放一个 `OnceLock<[u8;16]>` 懒初始化，
   `UUID.randomUUID()` 等价物（v4：`u[6] = (u[6]&0x0f)|0x40`，`u[8] = (u[8]&0x3f)|0x80`）。
   随机源用 `std::time::SystemTime` 纳秒 + 计数器混一个简单 hash 即可，
   或直接加 `rand` 依赖（当前 `alloy-proto` 无 rand，先看 Cargo.toml 再定）。
   语义上它不需要密码学强度，但**不要每次登录都变**——对齐原版行为。

**③ 调用点**：`engine/crates/alloy-net/src/connection.rs`（发登录成功的分支）传入该值。
   注意顺序不变：**先 `Set Compression`，再 `Login Success`**。

**④ 测试**：
   - `packet.rs` 单测 `write_login_success` 要断言末尾 16 字节
   - `engine/crates/alloy-net/tests/join_e2e.rs` 的客户端解码要吃掉 sessionId 并断言
     `len == 45`（名字长度 10 时）

### 5.3 顺带修正：play 阶段 Login 包的尾部顺序

反汇编 `ClientboundLoginPacket.write` 得到 26.2 的真实字段序：

```
playerId(int) hardcore(bool) levels(Set<ResourceKey<Level>>)
maxPlayers(varint) chunkRadius(varint) simulationDistance(varint)
reducedDebugInfo(bool) showDeathScreen(bool) doLimitedCrafting(bool)
commonPlayerSpawnInfo:
    dimensionType      ← ByteBufCodecs.holderRegistry(DIMENSION_TYPE) = VarInt 注册表 ID ✔ 我们写对了
    dimension          ← writeResourceKey = Identifier(String) ✔
    seed(long) gameType(byte) previousGameType(byte)
    isDebug(bool) isFlat(bool)
    lastDeathLocation(Optional<GlobalPos>) portalCooldown(varint) seaLevel(varint)
onlineMode(bool)        ← ★ 在 enforcesSecureChat 之前
enforcesSecureChat(bool)
```

我们目前写的是 `enforces_secure_chat` 再 `trailing_flag`，**顺序反了**。
两者都取 false 时字节恰好相同（都是 0x00）所以没炸，但语义错位，必须改：
把 `trailing_flag` 改名/改为 `online_mode`，并挪到 `enforces_secure_chat` 之前。

---

## 6. ★ 重大工具发现：官方 server jar 未混淆

这是后续所有协议问题的**权威 oracle**，比抓包更快更准。

```bash
# 解包（%TEMP%\mc262 是上次的临时目录，可能已被清理，重下即可）
cd $TEMP/mc262 && mkdir -p cls && cd cls
/e/JavaRunTime/jdk25/bin/jar xf ../versions/26.2/server-26.2.jar net/minecraft/network/protocol/

# 反汇编任意包类
/e/JavaRunTime/jdk25/bin/javap -p -c -cp . net.minecraft.network.protocol.login.ClientboundLoginFinishedPacket
```

要点：
- 26.2 的 `version.json` **不再提供 `client_mappings` / `server_mappings`**，
  但也**不再提供 `protocolVersion`**（和之前发现一致：manifest 和 version.json 都改结构了）。
- 但 server jar 里的类名是**可读的**（`net/minecraft/network/protocol/...`），直接 javap 就行。
- `Packet.codec(...)` / `StreamCodec.composite(...)` 的参数顺序就是线上字节顺序。
- 拿不准某个 `Holder` 字段是 VarInt 还是 String，就去 `javap` 它的 `STREAM_CODEC`：
  `holderRegistry(...)` = VarInt，`writeResourceKey` = String。

**建议下一步逐个核对的类**（play 阶段还没核完）：

```
net/minecraft/network/protocol/game/ClientboundLevelChunkWithLightPacket
net/minecraft/network/protocol/game/ClientboundRegistryDataPacket      （配置阶段注册表）
net/minecraft/network/protocol/configuration/ClientboundSelectKnownPacks
net/minecraft/network/protocol/configuration/ClientboundFinishConfigurationPacket
net/minecraft/network/protocol/game/ClientboundPlayerPositionPacket
net/minecraft/network/protocol/game/ClientboundSetTimePacket
```

---

## 7. 抓包复现步骤

```bash
export PATH="/f/cache/cargo/bin:$PATH"

# 1) 起官方 26.2 服务端（离线模式、超平坦、端口 25599）
cd $TEMP/mc262
/e/JavaRunTime/jdk25/bin/java -Xmx2G -jar server-26.2.jar nogui > server.log 2>&1 &
# 等 logs/latest.log 出现 "Done (x.xxs)!"

# 2) 抓包
cd F:/luolingy/rust-mc/engine
./target/debug/alloy-probe --addr 127.0.0.1:25599 --name AlloyProbe \
    --out $TEMP/capture --idle-ms 3000 --max-duration-ms 25000

# 3) 解析 frames.bin（index.tsv 记录 seq/phase/dir/id/len/offset）
```

`alloy-probe` 是模拟客户端：握手 → 登录 → 声明「0 个已知数据包」（逼服务端发全量注册表）
→ 确认配置完成 → 收 play 包并回 keepalive / accept_teleportation。
**注意**：它现在只能走到配置阶段末尾就空闲退出（`是否成功进服: 否`），
大概率是因为没回 `ClientboundFinishConfiguration` 之后的某个包，或注册表太大没发完。
排查时可加大 `--idle-ms`。

---

## 8. 待办清单（按优先级）

| # | 事项 | 说明 |
|---|---|---|
| 1 | **修 `login_finished` 的 sessionId** | 见 §5，用户实际阻塞点，必做 |
| 2 | **修 play Login 尾部 onlineMode/enforcesSecureChat 顺序** | 见 §5.3 |
| 3 | 用 javap 逐包核对 play 阶段全部出站包 | 见 §6 类清单 |
| 4 | 实机验证画面能进世界 | 用户有真实 26.2 客户端 |
| 5 | 注册表自产 | 现在配置阶段发的是写死的注册表，模组方块进不去 |
| 6 | 实体与多玩家同步 | 单玩家已通，多玩家没做 |
| 7 | 真实模组冒烟测试 | 目前只测了自写示例模组 |
| 8 | 引擎内存侧位打包区块存储 | 现在每块都重算 |
| 9 | 方块不透光度细化 | 玻璃/树叶/台阶目前一刀切 15 |

---

## 9. 踩过的坑（别再踩）

| 坑 | 症状 | 正解 |
|---|---|---|
| 压缩顺序写反 | 客户端把 `0x03` 当 `finish_configuration` | **先 Set Compression（未压缩帧），再 Login Success（压缩帧）** |
| 描述符有两个来源 | `NoClassDefFoundError` | `NameAndType.descriptor` **和** `field/method` 的 `descriptor_index` 都要改 |
| 注解属性没重映射 | `@SubscribeEvent` 静默失效 | 要解析 `RuntimeVisibleAnnotations` 的 `type_index` / `Foo.class` / 枚举 |
| 嵌套类没单独映射 | `NoClassDefFoundError: ...$ServerStarting` | `Outer$Inner` 必须单独一条映射 |
| `IEventBus` 写成 class | `VerifyError` | 必须是 **interface**（`INVOKEINTERFACE` vs `INVOKECLASS`） |
| 类加载器懒加载 | 提前关模组 jar → 崩 | 不能提前关闭 jar |
| `BitSet.toLongArray()` 有裁剪 | 光照掩码长度对不上 | 尾部全 0 的 long 要裁掉 |
| 调色板容器的 long 数组**不带长度前缀** | 客户端解区块包时 `readShort` 越界（`readerIndex(2245) + length(2) exceeds writerIndex(2246)`），整段错位 | `PalettedContainer$Data.write` 用的是 `writeFixedSizeLongArray`，个数由 `bits` 算。写成「VarInt 个数 + long 数组」就多 2 字节 |
| `read_exact` + 读超时 = 丢半帧 | 偶发的包损坏 / 后续包全部错位 | 服务端用 50ms 读超时做定时任务，`read_exact` 在帧中间超时会丢掉已读字节。改成「内部缓冲 + `take_frame` 增量拼帧」 |
| 进服后必须发 `game_event(13)` | 卡在「加载地形」界面，不报错，服务端只看到一堆 `client_tick_end` | 客户端 `LevelLoadTracker` 三段状态机，只有 `LEVEL_CHUNKS_LOAD_START` 能把 `WaitingForServer` 推到 `WaitingForPlayerChunk`。原版在首批区块发完后补这一发 |
| **bundle 分隔符不是 `addPacket` 注册的** | 客户端把 `level_chunk_with_light` 当 `keep_alive`、把 `login` 当 `light_update`（报 `LongArray with size 114 is bigger than allowed 6`） | `clientbound/play` 的 id 0 是 `ClientboundBundleDelimiterPacket`，由 `ProtocolInfoBuilder.withBundlePacket` 占住。只扫 `addPacket` 会整表左移一位。**服务端方向没有这个包** |
| 组件在线上是 NBT 不是 JSON | `Invalid tag id: 72`（72 就是 `{` 后面的长度字节） | `ComponentSerialization.STREAM_CODEC` 走 `writeNbt`：`0A` + compound；字符串是 **u16 长度**，不是 VarInt |
| 光照衰减 | 数值偏大 | 是 `1 + opacity`，不是 `max(1, opacity)` |
| Java 方块 ID 与 Rust 漂移 | `bedrock` Java=5 vs 官方 85 | 由 `gen-java-blocks.mjs` 派生，`build.sh` 里 `--check` 拦住 |
| 环境变量 | `cargo` 找不到 | `export PATH="/f/cache/cargo/bin:$PATH"` |

---

## 10. 上次会话最后的状态

- 官方 26.2 服务端已成功跑起来（`Done (4.654s)!`，监听 25599），抓包两轮，
  **根因已确认到字节级**，但**代码还没改**。
- 父目录 `F:\exeliang` → `F:\luolingy` 迁移打断了会话，
  `F:\exeliang\rust-mc` 已空，源码随迁移进新目录。
- **新会话第一步**：确认源码已落到 `F:\luolingy\rust-mc`（`engine/` `java/` 在不在），
  然后直接按 §5.2 改代码、按 §5.3 改字段序，跑 `./build.sh`，再让用户用真实客户端连一次。

---

# 附录 A · 开发历程（2026-12-01 全程记录）

> 记这一节的目的：让后来的人知道**每个决定是怎么来的**、哪些路走通过、哪些路是死胡同。
> 结论在 §4 / §5，过程在这里。

## A1. 立项：先探底，再决定造什么

**起点需求**：找一个 Rust 重写 Minecraft 的 GitHub 项目；若有，给它写一层 Java 模组兼容层
（Fabric / Forge / NeoForge 三大加载器），优先适配 MC 26.2；若没有，从零写引擎。

**探底结论**：找不到能承载「Java 模组二进制兼容」的现成项目。Rust 生态里的 MC 相关项目
要么是存档/协议解析库，要么是渲染器，没有一个实现了 Bukkit/Forge 级别的 Java 模组宿主。
于是走了第二条路：**自己写引擎 + 自己写兼容层**。

**当场定下的三条约束**（后面所有设计都受它们约束）：

1. 不追求全量 API 仿真，做**子集仿真 + 覆盖度报告**；
2. 类名只做**前缀平移**（`net/minecraft/**` → `dev/alloy/mc/**`），不改结构；
3. 重映射只改 `CONSTANT_Utf8` 的内容、**不增删常量池条目**。

第 3 条是关键取舍：它让 `Code` 属性可以原样搬运（不用重新解析字节码），
代价是**不能新增常量**，所以只能做重映射、不能做语义改写。这个约束一直没破过。

## A2. 第一步先把「版本事实」钉死

写 `tools/protocol-probe/probe.mjs`（零第三方依赖，自己解析 zip 中央目录 + inflateRaw），
从 jar 内 `version.json` 读真实协议号。这里踩了两个坑，都写进了 §9 坑表：

- 新版 `version_manifest_v2.json` **不再提供 `protocolVersion`**（旧版有）；
- jar 内 `version.json` 用**蛇形**命名（`protocol_version` / `java_version`），
  manifest 用**驼峰**，两处都要兜，否则拿到 null。

**钉死的事实**：26.2 = protocol **776** / DataVersion **4903** / Java **25**。
后面所有包 ID、字段布局都以这个为基准。

## A3. Rust 引擎骨架（7 个 crate）

```
alloy-core    BlockStateId、坐标等基础类型
alloy-proto   Writer/Reader、varint、字符串、UUID、NBT、包编解码
alloy-net     TCP 帧编解码、压缩、连接状态机
alloy-world   注册表、光照、区块、方块表
alloy-server  服务端主程序
alloy-jni     Java ↔ Rust 桥
alloy-probe   抓包/校验工具
```

这一阶段先把 **status ping** 打通（服务端能被客户端在多人列表里看见），
再往上叠登录链路。先做 status 是有意的：它只要一个包就能验证「帧编解码 + JSON 编码」全对，
比一上来就调登录链路好定位问题。

## A4. 进服链路：Handshake → Login → Configuration → Play

按状态机一段一段推。每段都用 `alloy-probe` 模拟客户端自测，不依赖真实游戏。

- **Handshake**：protocol 776 + `next_state=2`（login）
- **Login**：`hello` → 离线 UUID（`UUID.nameUUIDFromBytes("OfflinePlayer:<name>")` 等价物）
- **Configuration**：`select_known_packs` 回 0（逼服务端发全量注册表）、`client_information`、
  `finish_configuration`
- **Play**：`login`、`player_position`、`level_chunk_with_light`

这里定了一个**故意为之**的细节：`client_information` 不能紧跟着 `login_acknowledged` 一起发。
两个包可能被合进同一次 TCP 读取，服务端会用「登录阶段」的解码器连解两个，
把 `id=0x00` 的客户端信息当成 `hello` 解析而报错。所以**等收到第一个配置包再发**。

## A5. Java 兼容层：从「能加载」到「注解真的生效」

这块是整个项目最费劲的部分，按发现顺序记：

1. **常量池重映射**先做通：只改 `CONSTANT_Utf8`，`Code` 属性原样搬运。
2. **描述符有两个来源** —— `NameAndType.descriptor` **和** `field/method` 的 `descriptor_index`。
   一开始只改了前者，结果 `NoClassDefFoundError`。漏后者 = 类名改了但引用没改。
3. **`IEventBus` 必须是接口** —— 写成 class 会 `VerifyError`，
   因为字节码里是 `INVOKEINTERFACE`，指向 class 就是非法。
4. **`@SubscribeEvent` 静默失效** —— 这个坑最阴。方法确实被扫描到了，但注解读不出来。
   原因是 `RuntimeVisibleAnnotations` 属性里的 `type_index`、`Foo.class` 的 tag `c`、
   枚举的 tag `e`、嵌套注解 tag `@`、数组 tag `[` **全都要重映射**，
   否则 JVM 认为注解类型不存在，**静默丢弃**，不报错。补了 `remapAnnotationAttr` /
   `readAnnotation` / `readElementValue` / `readU2` 才通。
5. **嵌套类要单独映射** —— `ServerLifecycleEvents$ServerStarting` 没在映射表里，
   又是一次 `NoClassDefFoundError`。`Outer$Inner` 必须一条条列。

最后三加载器各自的 adapter 都通了，配 `fake-mc/` 桩做单元测试，
不依赖真实 Minecraft jar。

## A6. 光照：从「全亮」到「有形状的暗」

没有光照时区块整片发亮，看着像白模。补了 `alloy-world/src/light.rs`：

- **26 层掩码** = 段数 + 2（`j=0` 是世界下方，`j=1..24` 真实段，`j=25` 是世界之上）
- **天空列**先垂直铺到底，再**六邻 BFS 泛洪**横向扩散
- **衰减是 `1 + opacity`**，不是 `max(1, opacity)` —— 这个记错了会整体偏亮

写完一口气修了 5 处测试断言错误，全是**我自己的预期值算错**，不是实现错：

| 测试 | 错在哪 |
|---|---|
| `bitset_trims_trailing_zero_words` | 误以为 long 只写 1 字节，实际是 varint(1) + 8 字节大端 |
| `water_attenuates_more_than_air` | 衰减公式记成 `max(1,o)`，实际 `1+o`，期望值 13/11/9/8 |
| `light_spreads_sideways_under_an_overhang` | 天花板在 y=64、地面在 y=63，中间没有空气层 |
| `masks_cover_all_layers` | 地表 y=63 → 天空光层应为 17，不是 9 |
| `unused import` 一堆 | `MIN_SECTION_Y` / `SECTION_VOLUME` 挪进测试模块 |

**实测结果**：每块「天空光层=17、空=9」，对得上。

顺带把区块格式对齐到 **1.21.5+**：
`section = i16 非空气数 | 2 字节保留 | 方块容器 | 生物群系容器`。

## A7. 压缩：一次「顺手但收益巨大」的优化

自测时发现进服流量 **3064.1 KiB**，明显不对。原版登录后会协商压缩，我们没做。

补 `Set Compression(256)` 之后踩了个顺序坑：**必须先发 `Set Compression`（未压缩帧），
再发 `Login Success`（压缩帧）**。写反了客户端会把压缩包 ID `0x03` 当成
`finish_configuration`，直接错乱。

**效果：3064.1 KiB → 63.7 KiB，压到 2.1%。**

## A8. 事件桥接 + 方块回流

**事件桥接**：三套加载器的事件 API 形态完全不同（Forge/NeoForge 用 `IEventBus` + 注解，
Fabric 用函数式回调）。做法是让它们都扇出到同一个内部总线：

- Forge/NeoForge：反射扫 `@SubscribeEvent`，沿继承链
- Fabric：用 `java.lang.reflect.Proxy` 聚合回调
- `EventBridge.fireServerStarting` / `fireServerStarted` / `countListeners` 扇出三条通道

**实测**：三个示例模组各自注册监听器，引擎事件都能命中，`eventVersion` 拿到 `"26.2"`。

**方块回流**：模组注册的方块要能在 Rust 侧反查到。走 JNI：
`nativeRegisterBlock` / `nativeModBlockCount`，模组 ID 从 **32366** 起（官方 `0..32365`）。
实测 `demo_fabric:ruby_block` / `forge_demo:ruby_block` / `neoforge_demo:ruby_block`
都能反查回来。

**这里抓到一个隐蔽的一致性 bug**：Java 侧方块 ID 和 Rust 侧漂移了
（Java 认为 `bedrock` 是 5，官方是 85）。修法不是手工对齐，而是**派生**：
写 `tools/mcdata/gen-java-blocks.mjs` 从 `generated_blocks.rs` 正则解析生成
`GeneratedBlocks.java`（1196 个方块），并在 `java/build.sh` 开头加 `--check`，
不一致就构建失败。**从「记得同步」改成「不同步就编译不过」。**

## A9. 实机验证：真实客户端第一次连

到这一步自测全绿：Rust 108 项 + Java 108 项，根目录 `./build.sh` 全绿。

于是启动服务端（`--addr 0.0.0.0:25565 --seed 7 --view-distance 4`），
让用户用真实 26.2 客户端连。**结果：连不上。**

```
14:18:58  status request served  peer=127.0.0.1:62248
14:19:01  login attempt        peer=127.0.0.1:62255 player=crhy123
14:19:24  login attempt        peer=127.0.0.1:62268 player=crhy123
```

客户端报：`无法解码packet 'clientbound/minecraft:login_finished'`

**从日志读出的两条关键信息**：

1. 没有 protocol mismatch 警告 → 客户端确实是 776，版本号没问题；
2. 登录之后**再无任何日志**（没进配置阶段）→ 崩在登录阶段，不是后面。

先去找客户端 `latest.log`，没找到 —— 本机只有 BakaXL / PCL / PCLCE 启动器，
`%APPDATA%\.minecraft` 只有 `assets`，`D:\.minecraft` 是空的，`wmic` 被安全策略拦了。
**放弃从客户端取证，改用「拿官方服务端当 oracle」这条路。**

## A10. 诊断转折：把官方服务端当成唯一真相

思路：**不猜协议，抓真实字节**。

1. 从 `version_manifest_v2.json` → `piston-meta` 拿到 26.2 的 `server.jar`（58 MiB），
   下载到 `%TEMP%\mc262\`；
2. 写 `eula.txt` + `server.properties`（`online-mode=false`、`server-port=25599`、
   超平坦、`max-tick-time=-1`）；
3. 用 JDK 25 起服务端（`Done (4.654s)!`）；
4. 用 `alloy-probe` 连它抓包。

中间还踩了个**进程管理坑**：`(java ... &)` 子 shell 里 detach 的进程在 shell 退出时被杀，
日志只到 `Starting net.minecraft.server.Main` 就没了。改成重定向到文件 + 后台任务托管才稳。

**抓包结果**（`AlloyProbe` 那次，共 35 帧）：

```
[0] login  <- id=0x03 len=3      Set Compression(256)
[1] login  <- id=0x02 len=45     ← login_finished，45 字节
[2] config <- id=0x01            custom_payload (brand)
[3] config <- id=0x0c
[4] config <- id=0x0e            select_known_packs
[5..33] config <- id=0x07        registry_data ×29
[34] config <- id=0x0d
```

**关键一击**：`login_finished` 是 **45 字节**，我们只写 **29 字节**。

## A11. 根因确认：一个 16 字节的 UUID

先做**对照实验**排除偶然：换玩家名 `ProbeTwo` 再抓一次，尾部同样是 16 字节，
且第 6 字节是 `0x40`（UUID **v4** 的版本位）→ **随机 UUID，不是名字派生**。

然后去查权威定义。这里遇到一个坎：**26.2 的 `version.json` 不再提供
`client_mappings` / `server_mappings`**（和去掉 `protocolVersion` 是同一波策略），
社区协议库 `minecraft-data` 也还没收录 26.2。

**转机**：直接拆 `versions/26.2/server-26.2.jar` 时发现 ——
**类名根本没混淆**，`net/minecraft/network/protocol/login/ClientboundLoginFinishedPacket.class`
就在那儿。`javap -p -c` 一跑，答案直接出来：

```
record(GameProfile gameProfile, UUID sessionId)
STREAM_CODEC = composite(ByteBufCodecs.GAME_PROFILE, UUIDUtil.STREAM_CODEC)
```

再追 `sessionId` 从哪来：

```
ServerLoginPacketListenerImpl.startClientVerification
  → server.getConnection().getSessionId()
  → ServerConnectionListener.getSessionId()
      private volatile UUID sessionId;   // 懒初始化 UUID.randomUUID() 后缓存
```

**结论**：26.2 的 `login_finished` = `GameProfile(UUID + name + properties)` **+ sessionId(UUID)**，
sessionId 是**进程级**随机 UUID，一次生成、所有登录复用。

顺着这条线又核了 play 阶段的 `ClientboundLoginPacket` + `CommonPlayerSpawnInfo`，
发现两件事：

- `dimensionType` 是 `ByteBufCodecs.holderRegistry(...)` = **VarInt 注册表 ID** —— 我们写对了；
- 尾部顺序是 `onlineMode` → `enforcesSecureChat` —— **我们写反了**
  （两者都 false 时字节相同，所以一直没暴露）。

## A12. 被打断

正要动手改代码，父目录开始从 `F:\exeliang` 迁到 `F:\luolingy`，
`F:\exeliang\rust-mc` 被清空。为了不丢结论，先把这一份任务书和抓包证据落到新目录。

**所以：诊断已经完成到字节级，代码一行没改。** 接手的人直接照 §5.2 / §5.3 落地即可。

---

# 附录 B · 关键数字备查

| 指标 | 数值 |
|---|---|
| 协议版本 / DataVersion | 776 / 4903 |
| Java 要求 | 25（构建 `java/` 时仍用 JDK 11 语法） |
| Rust 测试 | 108 项全绿 |
| Java 测试 | 108 项全绿 |
| 官方方块 state 数 | 32366（`0..32365`），模组从 32366 起 |
| 生成方块数 | 1196 |
| 光照层数 | 26（段数 24 + 2） |
| 单段光照字节 | 2048 |
| 压缩阈值 | 256 |
| 压缩前后 | 3064.1 KiB → 63.7 KiB（2.1%） |
| `login_finished` 真实长度 | 45 字节（名字 10 字符时）；我们 29 字节 |
