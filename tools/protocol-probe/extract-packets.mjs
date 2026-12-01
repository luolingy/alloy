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
import { mkdtempSync, rmSync } from 'node:fs';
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
  const lines = text.split(/\r?\n/);
  let cur = null;
  for (const line of lines) {
    const m = /^\s{2}(?:private|public|static).*\b(lambda\$static\$\d+)\(/.exec(line);
    if (m) {
      cur = { name: m[1], body: [] };
      out.push(cur);
      continue;
    }
    if (/^\s{2}\S/.test(line) && !/^\s{2,}/.test(line)) {
      // 顶层成员声明，结束上一个方法体
      if (cur && !/^\s{2}\S.*\(.*\);\s*$/.test(line)) cur = null;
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
  return pkts;
}

// 判定 lambda 是 clientbound 还是 serverbound：看它引用的 PacketType 字段前缀
function flowOf(body) {
  const text = body.join('\n');
  if (/CLIENTBOUND_/.test(text) && !/SERVERBOUND_/.test(text)) return 'clientbound';
  if (/SERVERBOUND_/.test(text) && !/CLIENTBOUND_/.test(text)) return 'serverbound';
  return null;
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
  try {
    execFileSync(join(process.env.JAVA_HOME || '', 'bin', 'jar'), ['xf', jar, 'net/minecraft/network/protocol/'], {
      cwd: tmp,
      stdio: 'ignore',
    });
  } catch {
    // JAVA_HOME 没设就退化成系统 jar
    execFileSync('jar', ['xf', jar, 'net/minecraft/network/protocol/'], { cwd: tmp, stdio: 'ignore' });
  }

  const result = {};
  const wanted = stageArg === 'all' ? Object.keys(STAGES) : [stageArg];
  try {
    for (const stage of wanted) {
      const { cls } = STAGES[stage];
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
