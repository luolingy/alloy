#!/usr/bin/env node
// 反汇编单个包类，输出「字段序 + write() 调用序」，用来核对线上字节布局。
//
// 用法: node inspect-packet.mjs <classesDir> <FQCN...>
// 例:   node inspect-packet.mjs %TEMP%/mc262/cls2 net.minecraft.network.protocol.game.ClientboundSetTimePacket

import { execFileSync } from 'node:child_process';

const [dir, ...classes] = process.argv.slice(2);
if (!dir || classes.length === 0) {
  console.error('用法: inspect-packet.mjs <classesDir> <FQCN...>');
  process.exit(2);
}

const javap = process.env.JAVA_HOME ? `${process.env.JAVA_HOME}/bin/javap` : 'javap';

for (const cls of classes) {
  const text = execFileSync(javap, ['-p', '-c', '-cp', dir, cls], {
    encoding: 'utf8',
    maxBuffer: 32 * 1024 * 1024,
  });

  console.log(`\n${'='.repeat(70)}\n${cls}\n${'='.repeat(70)}`);

  // 1) 字段（record 组件按声明序 == 构造参数序）
  const fields = [...text.matchAll(/^  (?:private|public) final ([\w.$\[\]<>]+) (\w+);$/gm)]
    .map((m) => `  ${m[2]}: ${m[1]}`);
  if (fields.length) {
    console.log('\n-- 字段（声明序）--');
    console.log(fields.join('\n'));
  }

  // 2) write()/encode 方法的调用序
  const lines = text.split(/\r?\n/);
  let inWrite = false;
  const calls = [];
  for (const line of lines) {
    if (/^\s{2}(?:public|private|protected).*\b(?:write|encode)\s*\(/.test(line)) {
      inWrite = true;
      continue;
    }
    if (inWrite && /^\s{2}\S/.test(line)) inWrite = false;
    if (!inWrite) continue;
    const m = /\/\/\s+(?:Field|Method|InterfaceMethod|class)\s+(\S+?)(?::\(|:L|$)/.exec(line);
    if (m) {
      const ref = m[1];
      // 跳过纯 getstatic/putstatic 之外的无意义项，保留字节流相关
      if (/ByteBuf|StreamCodec|FriendlyByteBuf|writeResourceKey|\.write/.test(ref) || /^net\/minecraft\/(core|world|resources)/.test(ref)) {
        calls.push(`  ${ref.replace(/\//g, '.')}`);
      }
    }
  }
  if (calls.length) {
    console.log('\n-- write() 调用序 --');
    console.log([...new Set(calls)].join('\n'));
  }
}
