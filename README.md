# Alloy

用 Rust 重写的 Minecraft 服务端引擎，外加一层能加载 Fabric / Forge / NeoForge 模组的 Java 兼容层。

目标版本：**MC 26.2 / protocol 776 / DataVersion 4903 / Java 25**。

```
┌──────────────────────────────────────────────────────────────┐
│  真实 26.2 客户端（原版或带模组）                              │
└───────────────┬──────────────────────────────────────────────┘
                │ TCP，protocol 776
┌───────────────▼──────────────────────────────────────────────┐
│  alloy-net     握手 / 状态 / 登录 / 配置 / 游戏 状态机          │
│  alloy-proto   包编解码（包 id 表从官方 jar 提取）              │
│  alloy-world   方块表 / 区块编码 / 光照 / 超平坦生成            │
│  alloy-server  主程序                                          │
└───────────────┬──────────────────────────────────────────────┘
                │ JNI
┌───────────────▼──────────────────────────────────────────────┐
│  java/compat-core   常量池级字节码重映射 + 事件桥 + 注册表       │
│  java/testbed       测试宿主 + 三个加载器示例模组               │
└──────────────────────────────────────────────────────────────┘
```

## 现在能做什么

| 能力 | 状态 |
|---|---|
| 服务器列表显示（status ping） | ✅ MOTD / 版本 / 在线人数 |
| 完整进服链路 | ✅ 握手 → 登录 → 配置 → 游戏 |
| 压缩 | ✅ 阈值 256，进服流量 3064 KiB → 64 KiB（2.1%） |
| 世界渲染 | ✅ 超平坦，区块 + 天空光 + heightmap |
| 走动 | ✅ 跨区块自动补发/丢弃地形 |
| 多玩家 | ✅ tab 列表、互相看得见、移动同步、离开清理 |
| 聊天 | ✅ 全服广播，JSON 转义防注入 |
| Java 模组 | ⚠️ 加载器/事件桥/方块回流都有，但**未接进服务端进程**，真实 mod 实例化 0/12 |
| 挖掘方块 | ✅ 全服广播 `block_update`，改动区块重发 + 补发 `light_update` |
| 放置方块 | ✅ `use_item_on` + 快捷栏镜像，1054 种方块物品都能放 |
| 光照跨区块 | ✅ 生成时外扩一格；贴边改动会连带刷新邻居区块的光 |
| 实体（生物/掉落物） | ❌ 只有玩家 |
| 存档持久化 | ❌ 每次启动重新生成 |
| 地形生成 | ❌ 只有超平坦 |

> **模组兼容的现状与待办**：原版客户端可正常进服；装了 mod 的 Forge 客户端会在配置收尾阶段
> 因动态注册表缺失而断开（生态约束，非协议 bug）；服务端侧尚未执行 mod 代码。
> 完整清单、根因与接手顺序见交接文档 `HANDOFF.md`（内部资料，不随仓库发布）。

## 快速开始

```bash
# 一键构建 + 跑全部测试（Rust 255 项 + Java 18 项断言）
./build.sh

# 起服务器（一定要用 release，debug 慢 20 倍）
cd engine && cargo build --release -p alloy-server
./target/release/alloy-server --addr 0.0.0.0:25565 --seed 7 --view-distance 4
```

然后拿 26.2 客户端连 `localhost:25565`。

没有客户端也能验证：`alloy-probe` 是一个模拟客户端，会走完整条进服链路。

```bash
# 完整进服 + 打印报告
./target/release/alloy-probe --addr 127.0.0.1:25565 --name Tester

# 走到远处，验证区块流式下发
./target/release/alloy-probe --addr 127.0.0.1:25565 --name Walker --walk-to 100,60,0

# 发一条聊天（另一个探针能看到）
./target/release/alloy-probe --addr 127.0.0.1:25565 --name Talker --say "hello"

# 挖掉脚边一块方块，看服务端回 block_update
./target/release/alloy-probe --addr 127.0.0.1:25565 --name Digger --break 1,-61,1

# 右击地表方块的上面放一块石头（手上是服务端发的快捷栏第 0 格）
./target/release/alloy-probe --addr 127.0.0.1:25565 --name Builder --place 1,-61,1 --face up
```

## 目录

```
engine/crates/
  alloy-core     基础类型：方块状态 id、坐标、UUID（MD5 实现与 Java 逐字节一致）
  alloy-proto    协议：Writer/Reader、包 id 表、各阶段包编码器
  alloy-net      网络：VarInt 帧、zlib、连接状态机、服务端主循环、在线玩家表
  alloy-world    世界：方块表、调色板容器、section 编码、天空光、超平坦生成
  alloy-server   服务端主程序
  alloy-jni      Java ↔ Rust 桥（方块 id 由 Rust 分配，避免两侧漂移）
  alloy-probe    探针客户端（模拟客户端 / 抓包 / 校验）

java/
  compat-core    兼容层：ClassFile/MappingTable/ClassRemapper、事件总线、mc 桩实现
  testbed        测试宿主 + demo_fabric / forge_demo / neoforge_demo

tools/
  protocol-probe 从官方 server jar 提取包 id 表、反汇编包结构、解析注册表
  mcdata         从官方服务端导出方块表 / 物品表 / 实体类型表，并生成两侧代码

TASK.md          上一轮会话的任务书（问题诊断记录，含踩坑表）
ARCHITECTURE.md  设计约束与协议要点
```

## 数据从哪来

**不猜协议，全部从官方 26.2 服务端 jar 拿。** 官方 jar 没混淆，`javap` 出来的
`StreamCodec.composite(...)` 参数顺序就是线上字节顺序。

- 包 id 表：`tools/protocol-probe/extract-packets.mjs`
- 方块状态（1196 方块 / 32366 状态）：`tools/mcdata/DumpBlocks.java`
- 物品（1537 个，其中 1054 个是方块物品）：`tools/mcdata/DumpItems.java`
- 实体类型（`minecraft:player` = 156）：`tools/mcdata/DumpEntityTypes.java`
- 配置阶段的 29 个注册表：直接重放抓包内容（`.workbuddy-ai/capture-evidence/`）

Java 侧方块表由 Rust 侧派生（`tools/mcdata/gen-blocks.mjs`），`java/build.sh`
开头会 `--check`，两侧不一致就直接构建失败。

## 测试

```bash
cd engine && cargo test     # 227 项
./build.sh                  # 再加 Java 的 18 项断言
```
