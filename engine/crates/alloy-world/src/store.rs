//! 可修改的世界：在只读生成器之上叠一层「玩家改动」。
//!
//! 设计取舍：**不改 `FlatWorld`**，而是把改动记成稀疏的 `BlockPos → 状态` 覆盖表。
//! 好处是
//!
//! - 生成逻辑只有一份（`FlatWorld::generate_chunk_with`），不会两边漂移；
//! - 改动量通常远小于世界体积，稀疏表省内存；
//! - 想「重置世界」只要清空覆盖表。
//!
//! 代价是每读一个方块要查一次哈希表。区块有缓存（见 `alloy-server`），
//! 所以这个代价只落在「生成区块」这一条路径上。
//!
//! ⚠️ 已知限制：改一个方块只重算**它所在区块**的光照，不跨区块传播。
//! 在方块旁边挖洞时，隔壁区块的光照不会跟着变亮。要做到完全正确，
//! 需要把改动点的光值沿六个方向做一次跨区块的 BFS 增量更新。

use std::collections::HashMap;
use std::sync::RwLock;

use alloy_core::{BlockPos, ChunkPos, MAX_Y, MIN_Y};

use crate::world::{opacity_of_state, FlatWorld, GeneratedChunk};

/// 世界状态：只读生成器 + 玩家改动。
pub struct WorldStore {
    base: FlatWorld,
    /// 改动过的方块。`None` 表示「被挖掉了（空气）」。
    ///
    /// 用 `Option<u32>` 而不是直接存 0，是为了区分「没改过」和「改成空气」——
    /// 虽然对读取没区别，但统计/调试时能看出玩家挖了多少方块。
    overrides: RwLock<HashMap<BlockPos, Option<u32>>>,
}

impl WorldStore {
    pub fn new(seed: i64) -> Self {
        WorldStore {
            base: FlatWorld::new(seed),
            overrides: RwLock::new(HashMap::new()),
        }
    }

    pub fn seed(&self) -> i64 {
        self.base.seed
    }

    pub fn surface_y(&self) -> i32 {
        self.base.surface_y
    }

    pub fn spawn_position(&self) -> (f64, f64, f64) {
        self.base.spawn_position()
    }

    /// 玩家改过多少个方块。
    pub fn edit_count(&self) -> usize {
        self.overrides.read().unwrap().len()
    }

    /// 取方块状态（先查改动表，再问生成器）。
    pub fn block_at(&self, pos: BlockPos) -> u32 {
        if let Some(edited) = self.overrides.read().unwrap().get(&pos) {
            return edited.unwrap_or(0);
        }
        self.base.block_at(pos.x, pos.y, pos.z)
    }

    /// 改一个方块。返回是否真的发生了变化。
    ///
    /// 越界（y 超出世界高度）会被忽略 —— 客户端可能发来任意坐标。
    pub fn set_block(&self, pos: BlockPos, state: u32) -> bool {
        if !(MIN_Y..=MAX_Y).contains(&pos.y) {
            return false;
        }
        if self.block_at(pos) == state {
            return false;
        }
        self.overrides.write().unwrap().insert(pos, Some(state));
        true
    }

    /// 挖掉一个方块（置为空气）。返回是否真的挖掉了。
    pub fn break_block(&self, pos: BlockPos) -> bool {
        if self.block_at(pos) == 0 {
            return false;
        }
        self.set_block(pos, 0)
    }

    /// 放一个方块。只有目标是空气时才成功。
    ///
    /// 不像原版那样区分「可替换方块」（草丛、雪片、水），因为我们的世界
    /// 只有超平坦的石/土/草，没有这些东西。要支持的话在 `is_replaceable` 里加。
    pub fn place_block(&self, pos: BlockPos, state: u32) -> bool {
        if state == 0 {
            return false; // 放置空气没有意义
        }
        if self.block_at(pos) != 0 {
            return false; // 已经有方块了
        }
        self.set_block(pos, state)
    }

    /// 生成区块（生成结果 + 改动叠加）。
    pub fn generate_chunk(&self, pos: ChunkPos) -> GeneratedChunk {
        self.base
            .generate_chunk_with(pos, |x, y, z| self.block_at(BlockPos::new(x, y, z)))
    }

    /// 方块的不透光度。
    pub fn opacity_at(&self, pos: BlockPos) -> u8 {
        opacity_of_state(self.block_at(pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> WorldStore {
        WorldStore::new(7)
    }

    fn stone() -> u32 {
        crate::first_state("minecraft:stone").expect("官方方块表里必须有 stone")
    }

    #[test]
    fn generated_blocks_are_visible() {
        let w = store();
        let surface = w.surface_y();
        assert_eq!(w.block_at(BlockPos::new(0, surface, 0)), w.base.grass);
        assert_eq!(w.block_at(BlockPos::new(0, surface - 1, 0)), w.base.dirt);
        assert_eq!(w.block_at(BlockPos::new(0, surface + 1, 0)), 0, "地表上方是空气");
    }

    #[test]
    fn break_block_makes_it_air() {
        let w = store();
        let pos = BlockPos::new(3, w.surface_y(), 4);
        assert_ne!(w.block_at(pos), 0);
        assert!(w.break_block(pos), "挖掉地表方块应该算变化");
        assert_eq!(w.block_at(pos), 0);
        assert_eq!(w.edit_count(), 1);
        assert!(!w.break_block(pos), "挖空气不算变化");
    }

    #[test]
    fn set_block_rejects_out_of_world_y() {
        let w = store();
        assert!(!w.set_block(BlockPos::new(0, MAX_Y + 1, 0), 1));
        assert!(!w.set_block(BlockPos::new(0, MIN_Y - 1, 0), 1));
        assert_eq!(w.edit_count(), 0, "越界坐标不该写进改动表");
    }

    #[test]
    fn set_block_is_noop_when_unchanged() {
        let w = store();
        let pos = BlockPos::new(0, w.surface_y(), 0);
        let state = w.block_at(pos);
        assert!(!w.set_block(pos, state), "写成同样的值不算变化");
        assert_eq!(w.edit_count(), 0);
    }

    #[test]
    fn edits_show_up_in_generated_chunk() {
        let w = store();
        let pos = BlockPos::new(5, w.surface_y(), 6);
        w.break_block(pos);

        let chunk = w.generate_chunk(ChunkPos::new(0, 0));
        // 该列最高点应该降到地表下一格
        let column = (pos.z as usize) * 16 + (pos.x as usize);
        assert_eq!(
            chunk.heights[column],
            w.surface_y() - 1,
            "heightmap 要跟着改动降下来"
        );
    }

    #[test]
    fn breaking_a_block_lets_sky_light_through() {
        let w = store();
        let surface = w.surface_y();
        let pos = BlockPos::new(2, surface, 2);
        w.break_block(pos);

        let chunk = w.generate_chunk(ChunkPos::new(0, 0));
        // 挖开之后，原本被地表挡住的那一格应该收到天空光
        assert_eq!(
            chunk.light.at(2, surface, 2),
            15,
            "挖开的洞应该是满光（这块区块重算过光照）"
        );
    }

    #[test]
    fn place_block_only_fills_air() {
        let w = store();
        let surface = w.surface_y();
        let air = BlockPos::new(1, surface + 1, 1);
        assert!(w.place_block(air, stone()), "空气格应该能放");
        assert_eq!(w.block_at(air), stone());

        assert!(
            !w.place_block(air, w.base.dirt),
            "已经有方块的格子不该被覆盖"
        );
        assert_eq!(w.block_at(air), stone());
    }

    #[test]
    fn place_block_refuses_air_state_and_out_of_world() {
        let w = store();
        let surface = w.surface_y();
        assert!(!w.place_block(BlockPos::new(0, surface + 1, 0), 0), "不能放空气");
        assert!(!w.place_block(BlockPos::new(0, MAX_Y + 1, 0), stone()));
        assert_eq!(w.edit_count(), 0);
    }

    #[test]
    fn placing_on_surface_raises_the_heightmap() {
        let w = store();
        let surface = w.surface_y();
        let pos = BlockPos::new(4, surface + 1, 4);
        assert!(w.place_block(pos, stone()));

        let chunk = w.generate_chunk(ChunkPos::new(0, 0));
        let column = (pos.z as usize) * 16 + (pos.x as usize);
        assert_eq!(chunk.heights[column], surface + 1, "heightmap 要跟着抬起来");
    }

    #[test]
    fn unedited_chunk_is_identical_to_base_generation() {
        let w = store();
        let a = w.generate_chunk(ChunkPos::new(2, 3));
        let b = w.base.generate_chunk(ChunkPos::new(2, 3));
        assert_eq!(a.sections_bytes(), b.sections_bytes());
        assert_eq!(a.heightmaps_bytes(), b.heightmaps_bytes());
        assert_eq!(a.heights, b.heights);
    }
}
