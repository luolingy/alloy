//! 超平坦世界生成。
//!
//! 现在只做「一层基岩 + 两层泥土 + 一层草方块」的超平坦世界 —— 目的是把
//! 协议链路和渲染跑通，地形生成器（噪声、生物群系、结构）是后续的事。
//!
//! 所有方块 id 都从 [`crate::generated_blocks`] 查，绝不手写常量。

use alloy_core::{ChunkPos, MAX_Y, MIN_SECTION_Y, MIN_Y, SECTION_HEIGHT};
use alloy_proto::packets::play::LightData;

use crate::chunk::{encode_heightmaps, encode_sections, Section, SECTION_COUNT_USIZE};
use crate::generated_blocks;
use crate::light::{compute_sky_light_region, SkyLight, LIGHT_LAYERS};

/// 平原生物群系在 `minecraft:worldgen/biome` 注册表里的下标（抓包实测 40）。
pub const BIOME_PLAINS: u32 = 40;

/// 超平坦世界配置。
#[derive(Debug, Clone)]
pub struct FlatWorld {
    pub seed: i64,
    /// 基岩所在 y（世界最低层）。
    pub bedrock_y: i32,
    /// 地表（草方块）所在 y。
    pub surface_y: i32,
    pub bedrock: u32,
    pub dirt: u32,
    pub grass: u32,
    pub biome_id: u32,
}

impl Default for FlatWorld {
    fn default() -> Self {
        Self::new(0)
    }
}

impl FlatWorld {
    /// 标准超平坦：基岩在 y=-64，泥土 -63/-62，草方块 -61。
    pub fn new(seed: i64) -> Self {
        FlatWorld {
            seed,
            bedrock_y: MIN_SECTION_Y * SECTION_HEIGHT, // -64
            surface_y: MIN_SECTION_Y * SECTION_HEIGHT + 3, // -61
            bedrock: generated_blocks::first_state("minecraft:bedrock").expect("bedrock 必须存在"),
            dirt: generated_blocks::first_state("minecraft:dirt").expect("dirt 必须存在"),
            // 草方块有两个状态（snowy=true/false），取第一个（snowy=true）会显示雪，
            // 所以显式取 snowy=false 的那个：first + 1。
            grass: generated_blocks::first_state("minecraft:grass_block").expect("grass_block 必须存在") + 1,
            biome_id: BIOME_PLAINS,
        }
    }

    /// 取某个方块坐标的方块状态 id。
    pub fn block_at(&self, _x: i32, y: i32, _z: i32) -> u32 {
        if y == self.bedrock_y {
            self.bedrock
        } else if y > self.bedrock_y && y < self.surface_y {
            self.dirt
        } else if y == self.surface_y {
            self.grass
        } else {
            0
        }
    }

    /// 方块的不透光度（0 = 透明）。
    pub fn opacity_at(&self, x: i32, y: i32, z: i32) -> u8 {
        let state = self.block_at(x, y, z);
        if state == 0 {
            return 0;
        }
        opacity_of_state(state)
    }

    /// 生成一个区块。
    pub fn generate_chunk(&self, pos: ChunkPos) -> GeneratedChunk {
        self.generate_chunk_with(pos, |x, y, z| self.block_at(x, y, z))
    }

    /// 用外部提供的取方块函数生成区块。
    ///
    /// [`crate::WorldStore`] 靠这个把「玩家改过的方块」叠在生成结果上，
    /// 而不用复制一份生成逻辑。
    pub fn generate_chunk_with<F>(&self, pos: ChunkPos, block_at: F) -> GeneratedChunk
    where
        F: Fn(i32, i32, i32) -> u32,
    {
        let origin_x = pos.x * 16;
        let origin_z = pos.z * 16;

        // 逐段构造：先把整段填成空气，再把非空气的格子放进去
        let mut sections: Vec<Section> = Vec::with_capacity(SECTION_COUNT_USIZE);
        for section_index in 0..SECTION_COUNT_USIZE {
            let base_y = (MIN_SECTION_Y + section_index as i32) * SECTION_HEIGHT;
            let top_y = base_y + SECTION_HEIGHT - 1;

            if top_y < self.bedrock_y || base_y > self.surface_y {
                sections.push(Section::air());
                continue;
            }

            let mut blocks = vec![0u32; 4096];
            for local_y in 0..16usize {
                let world_y = base_y + local_y as i32;
                for local_z in 0..16usize {
                    for local_x in 0..16usize {
                        let state = block_at(origin_x + local_x as i32, world_y, origin_z + local_z as i32);
                        if state != 0 {
                            blocks[(local_y * 16 + local_z) * 16 + local_x] = state;
                        }
                    }
                }
            }
            sections.push(Section::Paletted(blocks));
        }

        // heightmap：每列最高的非空气方块（改过方块之后不能再用 surface_y 一刀切）
        let mut heights = [self.bedrock_y - 1; 256];
        for local_z in 0..16usize {
            for local_x in 0..16usize {
                let wx = origin_x + local_x as i32;
                let wz = origin_z + local_z as i32;
                for y in (MIN_Y..=MAX_Y).rev() {
                    if block_at(wx, y, wz) != 0 {
                        heights[local_z * 16 + local_x] = y;
                        break;
                    }
                }
            }
        }

        // 光照：向四周多看一圈，否则区块边界会出现一条硬边（隔壁区块的光进不来）
        let light = compute_sky_light_region(origin_x, origin_z, 1, |wx, y, wz| {
            opacity_of_state(block_at(wx, y, wz))
        });

        GeneratedChunk {
            pos,
            sections,
            heights,
            light,
            biome_id: self.biome_id,
        }
    }

    /// 出生点（站在地表上方一格的中心）。
    pub fn spawn_position(&self) -> (f64, f64, f64) {
        (0.5, (self.surface_y + 1) as f64, 0.5)
    }
}

/// 方块状态的不透光度。
///
/// 只区分「完全透明」和「完全不透」，玻璃/树叶/台阶的细分是待办（见 TASK §8）。
pub fn opacity_of_state(state: u32) -> u8 {
    if state == 0 {
        return 0;
    }
    match generated_blocks::block_of_state(state).map(|b| b.name) {
        Some("minecraft:water") => 1,
        Some("minecraft:glass") | Some("minecraft:glass_pane") => 0,
        Some("minecraft:ice") => 3,
        _ => 15,
    }
}

/// 生成好的区块。
#[derive(Debug, Clone)]
pub struct GeneratedChunk {
    pub pos: ChunkPos,
    pub sections: Vec<Section>,
    pub heights: [i32; 256],
    pub light: SkyLight,
    pub biome_id: u32,
}

impl GeneratedChunk {
    /// section 字节流（24 段）。
    pub fn sections_bytes(&self) -> Vec<u8> {
        encode_sections(&self.sections, self.biome_id)
    }

    /// heightmap 字节流。
    pub fn heightmaps_bytes(&self) -> Vec<u8> {
        encode_heightmaps(&self.heights)
    }

    /// 光照数据（26 层掩码 + 天空光数组）。
    pub fn light_data(&self) -> LightData {
        sky_light_data(&self.light)
    }
}

/// 把一个区块的天空光编成线上格式。
///
/// 整块下发（`level_chunk_with_light`）和改方块后补发（`light_update`）
/// 共用这一份编码，两边不会漂移。
pub fn sky_light_data(light: &SkyLight) -> LightData {
    let sky_mask = light.non_empty_mask();
    let empty_sky_mask = light.empty_mask();

    // 只为「非空」的层发数组，顺序与掩码里置位的顺序一致
    let mut sky_arrays = Vec::new();
    for layer in 0..LIGHT_LAYERS {
        if sky_mask
            .get(layer / 64)
            .map(|w| (*w as u64 >> (layer % 64)) & 1 == 1)
            .unwrap_or(false)
        {
            sky_arrays.push(light.pack_layer(layer));
        }
    }

    LightData {
        sky_mask,
        block_mask: Vec::new(),
        empty_sky_mask,
        empty_block_mask: all_layers_mask(),
        sky_arrays,
        block_arrays: Vec::new(),
    }
}

/// 26 层全部置位的掩码（用于「整层无方块光」）。
pub fn all_layers_mask() -> Vec<i64> {
    let mut words = vec![0u64; LIGHT_LAYERS.div_ceil(64)];
    for layer in 0..LIGHT_LAYERS {
        words[layer / 64] |= 1u64 << (layer % 64);
    }
    crate::light::to_trimmed_longs(&words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_flat_layers() {
        let w = FlatWorld::default();
        assert_eq!(w.bedrock_y, -64);
        assert_eq!(w.surface_y, -61);
        assert_eq!(w.block_at(0, -64, 0), w.bedrock);
        assert_eq!(w.block_at(0, -63, 0), w.dirt);
        assert_eq!(w.block_at(0, -62, 0), w.dirt);
        assert_eq!(w.block_at(0, -61, 0), w.grass);
        assert_eq!(w.block_at(0, -60, 0), 0);
        assert_eq!(w.block_at(0, 100, 0), 0);
    }

    #[test]
    fn grass_is_snowy_false_variant() {
        let w = FlatWorld::default();
        let base = generated_blocks::first_state("minecraft:grass_block").unwrap();
        assert_eq!(w.grass, base + 1, "必须用 snowy=false 的草方块");
    }

    #[test]
    fn spawn_stands_on_surface() {
        let w = FlatWorld::default();
        let (x, y, z) = w.spawn_position();
        assert_eq!((x, z), (0.5, 0.5));
        assert_eq!(y, -60.0);
    }

    #[test]
    fn generated_chunk_has_24_sections() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(0, 0));
        assert_eq!(c.sections.len(), 24);
    }

    #[test]
    fn only_bottom_section_is_non_air() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(0, 0));
        assert!(!c.sections[0].is_air(), "第 0 段包含基岩/泥土/草");
        for s in &c.sections[1..] {
            assert!(s.is_air(), "上面的段应全是空气");
        }
    }

    #[test]
    fn bottom_section_has_4_layers_of_blocks() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(0, 0));
        // y=-64..-61 共 4 层 → 4*256 = 1024 个非空气方块
        assert_eq!(c.sections[0].non_air_count(), 1024);
    }

    #[test]
    fn heightmap_is_surface_y() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(3, -2));
        assert!(c.heights.iter().all(|h| *h == w.surface_y));
    }

    #[test]
    fn chunk_sections_bytes_nonempty() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(0, 0));
        let bytes = c.sections_bytes();
        assert!(bytes.len() > 100, "24 段至少上百字节，实际 {}", bytes.len());
    }

    #[test]
    fn light_above_surface_is_full() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(0, 0));
        assert_eq!(c.light.at(0, -60, 0), 15, "地表上方应满光");
        assert_eq!(c.light.at(0, 100, 0), 15);
    }

    #[test]
    fn light_below_surface_is_dark() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(0, 0));
        assert_eq!(c.light.at(0, -62, 0), 0);
    }

    #[test]
    fn light_data_masks_are_consistent() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(0, 0));
        let light = c.light_data();
        // 地面以下的层全 0 → 进 empty 掩码，不发数组；两者加起来必须覆盖 26 层
        let empty_layers = (light.empty_sky_mask.first().copied().unwrap_or(0) as u64).count_ones() as usize;
        assert_eq!(light.sky_arrays.len() + empty_layers, 26);
        assert!(!light.sky_arrays.is_empty(), "地表以上必须有天空光数组");
        assert!(light.block_arrays.is_empty());
        assert_eq!(light.empty_block_mask, all_layers_mask());
        for a in &light.sky_arrays {
            assert_eq!(a.len(), 2048);
        }
    }

    #[test]
    fn opacity_rules() {
        assert_eq!(opacity_of_state(0), 0);
        let water = generated_blocks::first_state("minecraft:water").unwrap();
        assert_eq!(opacity_of_state(water), 1);
        let stone = generated_blocks::first_state("minecraft:stone").unwrap();
        assert_eq!(opacity_of_state(stone), 15);
        let glass = generated_blocks::first_state("minecraft:glass").unwrap();
        assert_eq!(opacity_of_state(glass), 0);
    }

    #[test]
    fn chunk_position_is_preserved() {
        let w = FlatWorld::default();
        let c = w.generate_chunk(ChunkPos::new(-7, 12));
        assert_eq!(c.pos, ChunkPos::new(-7, 12));
    }

    #[test]
    fn all_layers_mask_is_one_long() {
        let m = all_layers_mask();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0] as u64, (1u64 << 26) - 1);
    }
}
