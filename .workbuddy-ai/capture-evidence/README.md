# 抓包证据（2026-12-01）

来自官方 MC 26.2 服务端（`server-26.2.jar`，离线模式，端口 25599），
用 `engine/target/debug/alloy-probe` 抓取。

- `frames.bin` —— 所有 s2c 载荷按顺序拼接
- `index.tsv` —— 每帧的 `seq / phase / dir / id / len / offset`

## 关键帧

`index.tsv` 里 `phase=login id=2` 的那一帧就是 `clientbound/minecraft:login_finished`，
45 字节，十六进制：

```
02 8d 45 95 d6 a6 da 36 52 bb 70 e8 b8 62 d6 de 7e
0a 41 6c 6c 6f 79 50 72 6f 62 65
00
1f ed 57 6e 9b 1e 45 89 84 91 69 9a da bc f5 13
```

| 段 | 字节数 | 含义 |
|---|---|---|
| `02` | 1 | packet id |
| `8d45…d67e` | 16 | GameProfile.id（离线 UUID v3） |
| `0a "AlloyProbe"` | 11 | GameProfile.name（stringUtf8(16)） |
| `00` | 1 | properties 数量 = 0 |
| `1fed…f513` | 16 | **sessionId（UUID v4）—— 我们之前漏掉的字段** |

`id=3` 那一帧是 `Set Compression`（阈值 `0x80 0x02` = 256），它**必须**在 login_finished 之前。

## 提取方式

```bash
node -e '
const fs=require("fs");
const d=process.env.TEMP+"/capture-evidence";
const bin=fs.readFileSync(d+"/frames.bin");
const idx=fs.readFileSync(d+"/index.tsv","utf8").trim().split("\n").slice(1).map(l=>l.split("\t"));
for(const r of idx){ if(r[1]==="login"){ const b=bin.subarray(+r[5], +r[5]+ +r[4]);
  console.log("id="+r[3], b.toString("hex").replace(/(..)/g,"$1 ")); } }
'
```

## 服务端侧交叉验证

```
net.minecraft.network.protocol.login.ClientboundLoginFinishedPacket
  record(GameProfile gameProfile, UUID sessionId)
  STREAM_CODEC = composite(ByteBufCodecs.GAME_PROFILE, UUIDUtil.STREAM_CODEC)
```

`sessionId` 由 `ServerConnectionListener.getSessionId()` 提供 —— `volatile UUID`，
懒初始化 `UUID.randomUUID()` 后缓存，**整个服务端进程共用一个**。
