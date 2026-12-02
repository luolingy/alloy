# mcdata —— 从官方 jar 导出的游戏数据

这里的每个文件都是**从官方 Minecraft 26.2 服务端 jar 跑出来的**，不是手抄的。
项目的第一条约束是「不猜」，所以数据必须可复现。

| 文件 | 内容 | 导出程序 |
|---|---|---|
| `blocks-26.2.tsv` | 32366 个方块状态（id / 注册名 / 属性） | `DumpBlocks.java` |
| `items.txt` | 1537 个物品，第三列是它能放置的方块状态 | `DumpItems.java` |
| `entities.txt` | 159 个实体类型（`minecraft:player` = 156） | `DumpEntityTypes.java` |

`gen-blocks.mjs` / `gen-items.mjs` 把上面这些转成两侧源码：

```
blocks-26.2.tsv → engine/crates/alloy-world/src/generated_blocks.rs
                → java/compat-core/.../blocks/GeneratedBlocks.java
items.txt       → engine/crates/alloy-world/src/generated_items.rs
```

两个脚本都支持 `--check`：只比对不重写，漂移就退出码 1。`./build.sh` 开头会跑这个，
所以「Rust 和 Java 的方块 id 不一致」这类事故没法再进主干。

## 怎么重新导出

前提：`server-26.2.jar` 是 bundler 结构，真正的服务端在
`META-INF/versions/26.2/server-26.2.jar` 里，依赖库在 `META-INF/libraries/` 下。

```bash
# 1) 解开 bundler（两个都是 jar，别搞混）
mkdir -p mc262 && cd mc262
unzip -o ../server-26.2.jar -d full

# 2) 拼 classpath
CP="full/META-INF/versions/26.2/server-26.2.jar"
for j in $(find full/META-INF/libraries -name '*.jar'); do CP="$CP;$j"; done

# 3) 跑导出（Java 25，单文件源码模式）
java -cp "$CP" /path/to/DumpItems.java
```

注意两点：

- **日志会混进 stdout**。官方服务端初始化会往 stdout 打 log4j 的行，
  导出结果也走 stdout，所以拿到的东西要过滤一遍：
  `grep -P '\[STDOUT\]: \d+\t' out.txt | sed 's/^.*\[STDOUT\]: //'`
- **`Bootstrap.bootStrap()` 必须先跑**，否则注册表是空的。

## 为什么物品表要存「能放置的方块状态」

`serverbound/use_item_on` 里没有物品信息，只有「点了哪个方块、哪个面」。
服务端要放方块，只能拿自己维护的手持物品去查「这个物品能变成哪个方块」，
也就是 `BlockItem.getBlock().defaultBlockState()` 的 id。
非 BlockItem（剑、苹果、水桶）第三列是 `-`。
