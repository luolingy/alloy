//! 区块编码：section 头、调色板容器、heightmap。
//!
//! 26.2 的 section 线上格式（实测自 `LevelChunkSection.write`）：
//! ```text
//! i16  nonEmptyBlockCount
//! i16  fluidCount          ← 不是「保留字节」，是流体数量
//! 方块 PalettedContainer
//! 生物群系 PalettedContainer
//! ```
//!
//! 调色板容器（`PalettedContainer$Data.write`）：
//! ```text
//! u8    bitsPerEntry
//! bits == 0 → VarInt 单值（没有 long 数组）
//! bits  > 0 → VarInt 调色板长度 + 每项 VarInt，然后 long 数组
//! ```
//!
//! ★ long 数组**不带长度前缀**（`writeFixedSizeLongArray` / `readFixedSizeLongArray`），
//! 个数由 `bits` 和容量算出来。写成「VarInt 个数 + long 数组」会整段错位。

use alloy_core::{BlockStateId, MIN_SECTION_Y, SECTION_COUNT};

/// 一个 section 内的方块数。
pub const SECTION_VOLUME: usize = 4096;
/// 一个 section 内的生物群系数（4×4×4）。
pub const BIOME_VOLUME: usize = 64;
/// 方块调色板的最小位宽。
pub const MIN_BLOCK_BITS: u8 = 4;
/// 生物群系调色板的最小位宽。
pub const MIN_BIOME_BITS: u8 = 1;
/// 超过这个位宽就走「全局调色板」（不写调色板表）。
pub const MAX_LOCAL_BITS: u8 = 8;

/// 一个 section 的内容。
#[derive(Debug, Clone)]
pub enum Section {
    /// 整段同一种方块（空气段最常见，编码后只要 5 字节）。
    Uniform(BlockStateId),
    /// 混合方块。
    Paletted(Vec<u32>),
}

impl Section {
    pub fn air() -> Self {
        Section::Uniform(BlockStateId::AIR)
    }

    pub fn uniform(block: BlockStateId) -> Self {
        Section::Uniform(block)
    }

    /// 取某下标（0..4096）的方块状态。
    pub fn get(&self, index: usize) -> u32 {
        match self {
            Section::Uniform(b) => b.0,
            Section::Paletted(v) => v[index],
        }
    }

    /// 非空气方块数量。
    pub fn non_air_count(&self) -> i16 {
        match self {
            Section::Uniform(b) => {
                if b.is_air() {
                    0
                } else {
                    SECTION_VOLUME as i16
                }
            }
            Section::Paletted(v) => v.iter().filter(|s| **s != 0).count() as i16,
        }
    }

    /// 是否整段都是空气。
    pub fn is_air(&self) -> bool {
        match self {
            Section::Uniform(b) => b.is_air(),
            Section::Paletted(v) => v.iter().all(|s| *s == 0),
        }
    }
}

/// 计算表示 `n` 个不同值需要多少位。
fn bits_for(n: usize) -> u8 {
    let mut bits = 1u8;
    while (1usize << bits) < n {
        bits += 1;
    }
    bits
}

/// 把一串值编码成调色板容器。
///
/// - 只有一种值 → `bits=0` + 单值
/// - 位宽 ≤ [`MAX_LOCAL_BITS`] → 局部调色板
/// - 否则 → 全局调色板（`bits` 直接是注册表位宽，不写调色板表）
pub fn encode_paletted(values: &[u32], min_bits: u8, global_bits: u8) -> Vec<u8> {
    let mut palette: Vec<u32> = Vec::new();
    for v in values {
        if !palette.contains(v) {
            palette.push(*v);
        }
    }

    let mut out = Vec::new();

    // 单值：bits = 0，后面跟 VarInt 值
    if palette.len() <= 1 {
        out.push(0);
        write_varint(&mut out, palette.first().copied().unwrap_or(0) as i32);
        return out;
    }

    let local_bits = bits_for(palette.len()).max(min_bits);
    let direct = local_bits > MAX_LOCAL_BITS;
    let bits = if direct { global_bits } else { local_bits };

    out.push(bits);

    if !direct {
        write_varint(&mut out, palette.len() as i32);
        for p in &palette {
            write_varint(&mut out, *p as i32);
        }
    }

    // 打包：每个 long 独立装 values_per_long 个值（不跨 long）
    let values_per_long = (64 / bits as usize).max(1);
    let long_count = values.len().div_ceil(values_per_long);
    let mut longs = vec![0u64; long_count];
    // ★ long 数组**不带长度前缀**：26.2 的 `Data.write` 用的是
    // `writeFixedSizeLongArray`（只写 long 本身），读侧 `readFixedSizeLongArray`
    // 按 `storage.getRaw().length` 读固定个数。多写一个 VarInt 会让客户端
    // 把长度当成第一个 long 的低位，整段错位。
    let mask = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };

    for (i, v) in values.iter().enumerate() {
        let value = if direct {
            *v as u64
        } else {
            palette.iter().position(|p| p == v).unwrap_or(0) as u64
        };
        let long_index = i / values_per_long;
        let bit_index = (i % values_per_long) * bits as usize;
        longs[long_index] |= (value & mask) << bit_index;
    }

    for l in longs {
        out.extend_from_slice(&l.to_be_bytes());
    }
    out
}

fn write_varint(out: &mut Vec<u8>, value: i32) {
    let mut v = value as u32;
    loop {
        if v & !0x7F == 0 {
            out.push(v as u8);
            return;
        }
        out.push(((v & 0x7F) | 0x80) as u8);
        v >>= 7;
    }
}

/// 编码一个 section。
pub fn encode_section(section: &Section, biome_id: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(64);
    out.extend_from_slice(&section.non_air_count().to_be_bytes());
    // 流体数量：我们暂时不做流体，写 0（真实流体见待办）
    out.extend_from_slice(&0i16.to_be_bytes());

    let blocks: Vec<u32> = match section {
        Section::Uniform(b) => vec![b.0],
        Section::Paletted(v) => v.clone(),
    };
    out.extend_from_slice(&encode_paletted(&blocks, MIN_BLOCK_BITS, 15));

    // 生物群系：整段同一种
    let biomes = vec![biome_id; BIOME_VOLUME];
    out.extend_from_slice(&encode_paletted(&biomes, MIN_BIOME_BITS, 7));
    out
}

/// 编码整个区块柱的 section 数组（24 段，从最低段开始）。
pub fn encode_sections(sections: &[Section], biome_id: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for s in sections {
        out.extend_from_slice(&encode_section(s, biome_id));
    }
    out
}

/// heightmap 的位宽：世界高 384 → 需要 9 位。
pub const HEIGHTMAP_BITS: u8 = 9;
/// heightmap 的 long 数量（256 个值 / 每 long 7 个）。
pub const HEIGHTMAP_LONGS: usize = 256usize.div_ceil(64 / HEIGHTMAP_BITS as usize);

/// `Heightmap.Types` 的注册顺序：WORLD_SURFACE=0, MOTION_BLOCKING=1, …
pub const HEIGHTMAP_MOTION_BLOCKING: i32 = 1;

/// 编码 heightmaps（`ByteBufCodecs.map(Heightmap.Types, LONG_ARRAY)`）。
///
/// `heights[x + z*16]` 是最高的非空气方块的 y（没有方块时传世界最低 y - 1）。
/// 线上值 = `y - min_y + 1`。
pub fn encode_heightmaps(heights: &[i32; 256]) -> Vec<u8> {
    let mut out = Vec::new();
    write_varint(&mut out, 1); // 只有一个 heightmap
    write_varint(&mut out, HEIGHTMAP_MOTION_BLOCKING);

    let min_y = MIN_SECTION_Y * 16;
    let values_per_long = (64 / HEIGHTMAP_BITS as usize).max(1);
    let mut longs = vec![0u64; HEIGHTMAP_LONGS];
    let mask = (1u64 << HEIGHTMAP_BITS) - 1;

    for (i, h) in heights.iter().enumerate() {
        let v = ((h - min_y + 1).max(0) as u64) & mask;
        let long_index = i / values_per_long;
        let bit_index = (i % values_per_long) * HEIGHTMAP_BITS as usize;
        longs[long_index] |= v << bit_index;
    }

    write_varint(&mut out, HEIGHTMAP_LONGS as i32);
    for l in longs {
        out.extend_from_slice(&l.to_be_bytes());
    }
    out
}

/// 区块段数（24）。
pub const SECTION_COUNT_USIZE: usize = SECTION_COUNT as usize;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_section_is_tiny() {
        let bytes = encode_section(&Section::air(), 40);
        // i16 + i16 + (bits=0 + varint 0) + 生物群系容器
        assert!(bytes.len() <= 12, "空气段应该非常小，实际 {} 字节", bytes.len());
        assert_eq!(&bytes[0..2], &[0, 0], "非空气数为 0");
    }

    #[test]
    fn uniform_stone_section_counts_4096() {
        let s = Section::uniform(BlockStateId(1));
        let bytes = encode_section(&s, 40);
        assert_eq!(i16::from_be_bytes([bytes[0], bytes[1]]), 4096);
    }

    #[test]
    fn fluid_count_is_second_short() {
        let bytes = encode_section(&Section::air(), 40);
        assert_eq!(i16::from_be_bytes([bytes[2], bytes[3]]), 0);
    }

    /// 测试辅助：读一个 VarInt 并推进游标。
    fn read_varint(buf: &[u8], i: &mut usize) -> i32 {
        let mut value = 0i32;
        let mut shift = 0;
        loop {
            let b = buf[*i];
            *i += 1;
            value |= ((b & 0x7F) as i32) << shift;
            if b & 0x80 == 0 {
                return value;
            }
            shift += 7;
        }
    }

    #[test]
    fn single_value_palette_uses_bits_zero() {
        let out = encode_paletted(&[7; 4096], MIN_BLOCK_BITS, 15);
        assert_eq!(out[0], 0);
        assert_eq!(out[1], 7);
        assert_eq!(out.len(), 2, "单值调色板只有 2 字节");
    }

    #[test]
    fn two_value_palette_uses_min_bits_four() {
        let mut values = vec![0u32; 4096];
        values[0] = 1;
        let out = encode_paletted(&values, MIN_BLOCK_BITS, 15);
        assert_eq!(out[0], 4, "方块调色板最小 4 位");
        assert_eq!(out[1], 2, "调色板长度 2");
        // 调色板是「首次出现序」：index 0 是 1，所以先出现 1 再出现 0
        assert_eq!(&out[2..4], &[1, 0], "调色板内容按首次出现排序");
        // long 数组紧跟调色板，**没有**长度前缀：4096/16 = 256 个 long
        assert_eq!(out.len(), 4 + 256 * 8, "long 数组不带长度前缀");
    }

    #[test]
    fn palette_packing_matches_vanilla_layout() {
        // 4 位、每 long 装 16 个值；index 0 在最低 4 位
        // 前 16 个值是 0（空气），第 16/17 个是 1/2 → 调色板 [0, 1, 2]
        let mut values = vec![0u32; 4096];
        values[16] = 1;
        values[17] = 2;
        let out = encode_paletted(&values, MIN_BLOCK_BITS, 15);
        // 用解析的方式定位 long 数组，别手算偏移
        let mut i = 1usize;
        let pal_len = read_varint(&out, &mut i) as usize;
        i += pal_len;
        let long_start = i;
        let first = u64::from_be_bytes(out[long_start..long_start + 8].try_into().unwrap());
        let second = u64::from_be_bytes(out[long_start + 8..long_start + 16].try_into().unwrap());
        assert_eq!(first, 0, "第 0 个 long 全 0（16 个空气）");
        assert_eq!(second & 0xF, 1, "index 16 → 第 1 个 long 的低 4 位");
        assert_eq!((second >> 4) & 0xF, 2, "index 17 → 次 4 位");
    }

    #[test]
    fn direct_palette_when_too_many_values() {
        // 构造 300 种不同值 → 位宽 > 8，走全局调色板
        let values: Vec<u32> = (0..4096).map(|i| (i % 300) as u32).collect();
        let out = encode_paletted(&values, MIN_BLOCK_BITS, 15);
        assert_eq!(out[0], 15, "全局调色板位宽应为 15");
    }

    #[test]
    fn heightmap_has_37_longs() {
        let heights = [63i32; 256];
        let out = encode_heightmaps(&heights);
        // count=1, type=1, long_count=37
        assert_eq!(out[0], 1);
        assert_eq!(out[1], HEIGHTMAP_MOTION_BLOCKING as u8);
        assert_eq!(out[2] as usize, HEIGHTMAP_LONGS);
        assert_eq!(out.len(), 3 + HEIGHTMAP_LONGS * 8);
    }

    #[test]
    fn heightmap_value_is_relative_to_min_y() {
        let heights = [63i32; 256];
        let out = encode_heightmaps(&heights);
        let first = u64::from_be_bytes(out[3..11].try_into().unwrap());
        // 63 - (-64) + 1 = 128
        assert_eq!(first & 0x1FF, 128);
    }

    #[test]
    fn bits_for_examples() {
        assert_eq!(bits_for(2), 1);
        assert_eq!(bits_for(3), 2);
        assert_eq!(bits_for(16), 4);
        assert_eq!(bits_for(17), 5);
        assert_eq!(bits_for(32366), 15);
    }

    #[test]
    fn non_air_count_of_mixed_section() {
        let mut values = vec![0u32; SECTION_VOLUME];
        for v in values.iter_mut().take(100) {
            *v = 1;
        }
        assert_eq!(Section::Paletted(values).non_air_count(), 100);
    }

    #[test]
    fn sections_encode_to_24_sections() {
        let sections: Vec<Section> = (0..SECTION_COUNT_USIZE).map(|_| Section::air()).collect();
        let bytes = encode_sections(&sections, 40);
        assert!(bytes.len() >= SECTION_COUNT_USIZE * 4);
    }

    /// 按 26.2 客户端 `LevelChunkSection.read` 的规则跳过一个调色板容器。
    ///
    /// 和我们的编码**故意分开实现**：这边只看线上规则（`bits` 决定 long 个数，
    /// long 数组没有长度前缀），不复用 `encode_paletted`，否则写错了一起错。
    fn skip_paletted_like_client(buf: &[u8], i: &mut usize, volume: usize) {
        let bits = buf[*i];
        *i += 1;
        if bits == 0 {
            // 单值调色板：一个 VarInt 值，没有 long 数组
            let _ = read_varint(buf, i);
            return;
        }
        if bits <= MAX_LOCAL_BITS {
            let pal_len = read_varint(buf, i) as usize;
            for _ in 0..pal_len {
                let _ = read_varint(buf, i);
            }
        }
        let per_long = (64 / bits as usize).max(1);
        *i += volume.div_ceil(per_long) * 8;
    }

    #[test]
    fn sections_read_back_like_the_client() {
        // 一段混合 + 23 段空气：覆盖 bits>0 和 bits==0 两条路径
        let mut values = vec![0u32; SECTION_VOLUME];
        for v in values.iter_mut().take(1024) {
            *v = 3;
        }
        let mut sections = vec![Section::Paletted(values)];
        sections.extend((1..SECTION_COUNT_USIZE).map(|_| Section::air()));

        let bytes = encode_sections(&sections, 40);
        let mut i = 0usize;
        for s in 0..SECTION_COUNT_USIZE {
            i += 4; // nonEmptyBlockCount + fluidCount
            skip_paletted_like_client(&bytes, &mut i, SECTION_VOLUME);
            skip_paletted_like_client(&bytes, &mut i, BIOME_VOLUME);
            assert!(i <= bytes.len(), "第 {s} 段解析越界（{i} > {}）", bytes.len());
        }
        assert_eq!(i, bytes.len(), "客户端读完之后必须一个字节不剩");
    }

    #[test]
    fn long_array_has_no_length_prefix() {
        // 4 位、4096 格 → 256 个 long；编码长度必须是
        // 1(bits) + 1(调色板长度) + 2(调色板) + 256*8，一个前缀都不多。
        let mut values = vec![0u32; SECTION_VOLUME];
        values[0] = 1;
        let out = encode_paletted(&values, MIN_BLOCK_BITS, 15);
        assert_eq!(out.len(), 1 + 1 + 2 + 256 * 8);
    }
}
