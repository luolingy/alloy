#!/usr/bin/env node
// 从官方 server jar（26.2，类名未混淆）提取每个协议阶段的 packet id 表。
//
// 原理：xxxProtocols 的 lambda$static$N(ProtocolInfoBuilder) 里按顺序调用
//   .addPacket(PacketType, Packet.STREAM_CODEC)
// addPacket 的调用顺序 == 线上的 packet id 顺序（0 起）。
//
// 用法：
//   node extract-packets.mjs <server.jar> [--json] [--stage login|config|play|all]
//
// 依赖 javap（JDK 21+）。

import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const STAGES = {
  login: { cls: 'net.minecraft.network.protocol.login.LoginProtocols', pkg: 'login' },
  config: { cls: 'net.minecraft.network.protocol.configuration.ConfigurationProtocols', pkg: 'configuration' },
  play: { cls: 'net.minecraft.network.protocol.game.GameProtocols', pkg: 'game' },
};

function findJavap() {
  const candidates = [];
  if (process.env.JAVA_HOME) candidates.push(join(process.env.JAVA_HOME, 'bin', 'javap'));
  candidates.push('javap');
  for (const c of candidates) {
    try {
      execFileSync(c, ['-version'], { stdio: 'ignore' });
      return c;
    } catch { /* next */ }
  }
  throw new Error('找不到 javap，请设置 JAVA_HOME 指向 JDK 21+');
}

function dump(javap, classpath, cls) {
  return execFileSync(javap, ['-p', '-c', '-cp', classpath, cls], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
}

// 从 javap 输出里抓 "private static void lambda$static$N(...)" 方法体
function methodBodies(text) {
  const out = [];
  let cur = null;
  for (const line of text.split(/\r?\n/)) {
    const m = /^\s{2}(?:private|public|static).*\b(lambda\$static\$\d+)\(/.exec(line);
    if (m) {
      cur = { name: m[1], body: [] };
      out.push(cur);
      continue;
    }
    // javap 里「成员声明」是两格缩进、「字节码」是四格以上。
    // 遇到别的成员就把当前方法体关掉，否则最后一个 lambda 会把 static{}
    // 和后续所有成员的行都吞进来，flowOf 就会看到两个方向的字段名而返回 null。
    if (/^ {2}\S/.test(line)) {
      cur = null;
      continue;
    }
    if (cur) cur.body.push(line);
  }
  return out;
}

// 一个方法体里按顺序抽出被 addPacket 的 packet 类名
function packetsInBody(body) {
  const pkts = [];
  const text = body.join('\n');
  const re = /getstatic\s+#\d+\s+\/\/\s+Field\s+(net\/minecraft\/network\/protocol\/[\w/$]+)\.[A-Z_]+:Lnet\/minecraft\/network\/codec\/StreamCodec;/g;
  let m;
  while ((m = re.exec(text))) {
    pkts.push(m[1].replace(/\//g, '.'));
  }
  // ★ 坑：bundler 的分隔符包（ClientboundBundleDelimiterPacket）不是用 addPacket
  // 注册的，而是 ProtocolInfoBuilder.withBundlePacket(...) 悄悄占了 **id 0**。
  // 只扫 addPacket 会整张表左移一位 —— 症状是客户端把 level_chunk_with_light
  // 当 keep_alive 解、把 login 当 light_update 解（报 LongArray size 越界）。
  if (/withBundlePacket/.test(text)) {
    const d = /class\s+(net\/minecraft\/network\/protocol\/[\w/$]*BundleDelimiterPacket)/.exec(text);
    if (d) pkts.unshift(d[1].replace(/\//g, '.'));
  }
  return pkts;
}

// 判定 lambda 是 clientbound 还是 serverbound：看它引用的 PacketType 字段前缀
function flowOf(body) {
  const text = body.join('\n');
  if (/CLIENTBOUND_/.test(text) && !/SERVERBOUND_/.test(text)) return 'clientbound';
  if (/SERVERBOUND_/.test(text) && !/CLIENTBOUND_/.test(text)) return 'serverbound';
  return null;
}

// 判断 jar 里有没有某个条目（`unzip -Z1` 只列名字，不落盘）。
function hasEntry(jar, pattern) {
  try {
    const out = execFileSync('unzip', ['-Z1', jar, pattern], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    });
    return out.trim().length > 0;
  } catch {
    return false;
  }
}

// 找到真正装着协议类的 jar。
//
// ★ 坑：官方 server jar 是 **bundler**：外层只有 4 个 net/minecraft/bundler/*.class，
// 真正的游戏类在 META-INF/versions/<ver>/server-<ver>.jar 里，得再解一层。
// 只解这一个文件（25MB），不要整包解 —— 几千个小文件被杀软逐个扫描会挂几分钟。
function resolveClassJar(jar, tmp) {
  if (hasEntry(jar, 'net/minecraft/network/protocol/game/GameProtocols.class')) return jar;

  // unzip 的 `*` 不跨 `/`，内嵌 jar 要写两级通配符。
  execFileSync('unzip', ['-q', '-o', jar, 'META-INF/versions/*/*'], { cwd: tmp, stdio: 'ignore' });
  const versions = join(tmp, 'META-INF', 'versions');
  if (!existsSync(versions)) throw new Error(`jar 里既没有协议类也没有内嵌 server jar：${jar}`);
  const inner = [];
  for (const ver of readdirSync(versions)) {
    const dir = join(versions, ver);
    if (!statSync(dir).isDirectory()) continue;
    for (const f of readdirSync(dir)) if (f.endsWith('.jar')) inner.push(join(dir, f));
  }
  if (inner.length === 0) throw new Error(`jar 里既没有协议类也没有内嵌 server jar：${jar}`);
  return inner[0];
}

// 只解某个阶段的 *Protocols*.class —— javap 反汇编不需要依赖类。
function extractStage(classJar, pkg, tmp) {
  execFileSync(
    'unzip',
    ['-q', '-o', classJar, `net/minecraft/network/protocol/${pkg}/*Protocols*.class`],
    { cwd: tmp, stdio: 'ignore' },
  );
}

function main() {
  const args = process.argv.slice(2);
  const jar = args.find((a) => !a.startsWith('--'));
  const asJson = args.includes('--json');
  const stageArg = (args.find((a) => a.startsWith('--stage=')) || '').split('=')[1] || 'all';
  if (!jar) {
    console.error('用法: extract-packets.mjs <server.jar> [--json] [--stage=login|config|play|all]');
    process.exit(2);
  }

  const javap = findJavap();
  const tmp = mkdtempSync(join(tmpdir(), 'alloy-probe-'));
  const classJar = resolveClassJar(jar, tmp);

  const result = {};
  const wanted = stageArg === 'all' ? Object.keys(STAGES) : [stageArg];
  try {
    for (const stage of wanted) {
      const { cls, pkg } = STAGES[stage];
      extractStage(classJar, pkg, tmp);
      const text = dump(javap, tmp, cls);
      const tables = { clientbound: [], serverbound: [] };
      for (const mb of methodBodies(text)) {
        const flow = flowOf(mb.body);
        if (!flow) continue;
        const pkts = packetsInBody(mb.body);
        if (pkts.length === 0) continue;
        tables[flow] = pkts.map((name, id) => ({ id, class: name }));
      }
      result[stage] = tables;
    }
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }

  if (asJson) {
    console.log(JSON.stringify(result, null, 2));
    return;
  }
  for (const [stage, tables] of Object.entries(result)) {
    for (const [flow, pkts] of Object.entries(tables)) {
      if (!pkts.length) continue;
      console.log(`\n== ${stage} / ${flow} (${pkts.length}) ==`);
      for (const p of pkts) {
        const short = p.class.replace('net.minecraft.network.protocol.', '');
        console.log(`  0x${p.id.toString(16).padStart(2, '0')}  ${short}`);
      }
    }
  }
}

main();
