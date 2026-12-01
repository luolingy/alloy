#!/usr/bin/env node
// 解析抓包证据里的 registry_data 帧，输出「注册表名 → 条目名列表」。
//
// 用途：我们的服务端直接重放官方 26.2 服务端下发的注册表数据（保证与客户端内置
// 方块/物品 ID 完全对齐），这个脚本用来确认重放内容、并查出 dimension_type 里
// minecraft:overworld 的注册表下标（play 阶段 Login 包要用这个 VarInt）。
//
// 用法: node dump-registries.mjs [captureDir]

import { readFileSync } from 'node:fs';
import { join } from 'node:path';

const dir = process.argv[2] || '.workbuddy-ai/capture-evidence';
const full = (process.argv.find((a) => a.startsWith('--full=')) || '').split('=')[1];
const bin = readFileSync(join(dir, 'frames.bin'));
const rows = readFileSync(join(dir, 'index.tsv'), 'utf8')
  .trim()
  .split('\n')
  .slice(1)
  .map((l) => l.split('\t'));

class Buf {
  constructor(b, p = 0) { this.b = b; this.p = p; }
  u8() { return this.b[this.p++]; }
  i16() { const v = this.b.readInt16BE(this.p); this.p += 2; return v; }
  u16() { const v = this.b.readUInt16BE(this.p); this.p += 2; return v; }
  i32() { const v = this.b.readInt32BE(this.p); this.p += 4; return v; }
  i64() { const v = this.b.readBigInt64BE(this.p); this.p += 8; return v; }
  f32() { const v = this.b.readFloatBE(this.p); this.p += 4; return v; }
  f64() { const v = this.b.readDoubleBE(this.p); this.p += 8; return v; }
  varint() {
    let v = 0, shift = 0, b;
    do { b = this.b[this.p++]; v |= (b & 0x7f) << shift; shift += 7; } while (b & 0x80);
    return v | 0;
  }
  str() { const n = this.varint(); const s = this.b.toString('utf8', this.p, this.p + n); this.p += n; return s; }
  skip(n) { this.p += n; }
}

// 网络 NBT（1.20.2+）：根标签没有名字，直接 type + payload
function skipNbt(b) {
  const type = b.u8();
  if (type === 0) return;
  skipPayload(b, type);
}

function skipPayload(b, type) {
  switch (type) {
    case 1: b.skip(1); break;
    case 2: b.skip(2); break;
    case 3: b.skip(4); break;
    case 4: b.skip(8); break;
    case 5: b.skip(4); break;
    case 6: b.skip(8); break;
    case 7: { const n = b.i32(); b.skip(n); break; }
    case 8: { const n = b.u16(); b.skip(n); break; }
    case 9: {
      const elem = b.u8();
      const n = b.i32();
      for (let i = 0; i < n; i++) skipPayload(b, elem);
      break;
    }
    case 10: {
      for (;;) {
        const t = b.u8();
        if (t === 0) break;
        const n = b.u16();
        b.skip(n);
        skipPayload(b, t);
      }
      break;
    }
    case 11: { const n = b.i32(); b.skip(n * 4); break; }
    case 12: { const n = b.i32(); b.skip(n * 8); break; }
    default: throw new Error(`未知 NBT tag ${type}`);
  }
}

const result = {};
for (const r of rows) {
  const [seq, phase, , id, len, offset] = r;
  if (phase !== 'config' || id !== '7') continue;
  const payload = bin.subarray(+offset, +offset + +len);
  const b = new Buf(payload);
  b.varint(); // packet id
  const registry = b.str();
  const count = b.varint();
  const entries = [];
  for (let i = 0; i < count; i++) {
    entries.push(b.str());
    if (b.u8() === 1) skipNbt(b);
  }
  if (b.p !== payload.length) {
    console.error(`警告: ${registry} 解析后剩余 ${payload.length - b.p} 字节（seq=${seq}）`);
  }
  result[registry] = { seq: +seq, bytes: +len, entries };
}

for (const [name, info] of Object.entries(result)) {
  console.log(`${name}  (${info.entries.length} 项, ${info.bytes} B)`);
  if (name === 'minecraft:dimension_type' || name === full) {
    info.entries.forEach((e, i) => console.log(`    [${i}] ${e}`));
  } else {
    console.log(`    ${info.entries.slice(0, 6).join(', ')}${info.entries.length > 6 ? ' …' : ''}`);
  }
}
console.log(`\n共 ${Object.keys(result).length} 个注册表`);
