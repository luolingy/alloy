//! 可修改的世界：在只读生成器之上叠一层「玩家改动」。
//!
//! 设计取舍：**不改 `FlatWorld`**，而是把改动记成稀疏的 `BlockPos → 状态` 覆盖表。
//! 好处是
//!
//! - 生成逻辑只有一份（`FlatWorld::generate_chunk_with`），不会两边漂移；
//! - 改动量通常远小于世界体积，稀疏表省内存；
//! - 想「重置世界」只要清空覆盖表。
//!
//! 代价是每读一个方块要查一次哈希表。为了不把这个代价摊到全世界上，
//! 这里记了一份 [`WorldStore::is_dirty`] 名单：只有被改动波及的区块才走慢路径，
//! 其余区块直接走 `FlatWorld` 的纯函数生成。
//!
//! ## 光照是跨区块的
//!
//! 光照向四周外扩一格（见 [`compute_sky_light_region`]），所以改在区块边界的方块
//! 会连带改变**邻居区块**靠边那一列的光。两件事因此必须成对做：
//!
//! 1. [`chunks_affected_by`] 算出被波及的区块（自己 + 贴边时的邻居）；
//! 2. 生成时按这个名单标脏，缓存与「补发光照」也按这个名单处理。
//!
//! ⚠️ 剩下的限制：只外扩**一格**。若邻居靠边那一列自己也是横向照亮的（不是天光直射），
//! 它真实的光值我们看不到，边界会偏暗 —— 要彻底正确得沿六邻做跨区块 BFS 增量更新。

use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

use alloy_core::{BlockPos, ChunkPos, MAX_Y, MIN_Y};

use crate::light::{compute_sky_light_region, SkyLight};
use crate::world::{opacity_of_state, FlatWorld, GeneratedChunk};

/// 改一个方块会波及哪些区块（含自己）。
///
/// 光照外扩一格，所以只有贴着区块边界时才牵连邻居 —— 精确记账，不多不少。
/// 中间列只影响自己，这样绝大多数改动都只脏一个区块。
///
/// ★ 两个方向要取**笛卡尔积**：区块角上的方块（`lx == 0 && lz == 0`）会同时落在
/// 左邻居、下邻居、和**左下那个斜邻居**的外扩范围里 —— 斜邻居的 18×18 采样区
/// 在角上正好盖住它。只记四个正交邻居会漏掉这一块，边界上就会有一条不跟着变的光。
pub fn chunks_affected_by(pos: BlockPos) -> Vec<ChunkPos> {
    let chunk = pos.chunk();
    let (lx, lz) = (pos.local_x(), pos.local_z());
    let dxs: &[i32] = match lx {
        0 => &[-1, 0],
        15 => &[0, 1],
        _ => &[0],
    };
    let dzs: &[i32] = match lz {
        0 => &[-1, 0],
        15 => &[0, 1],
        _ => &[0],
    };
    let mut out = Vec::with_capacity(dxs.len() * dzs.len());
    for dx in dxs {
        for dz in dzs {
            out.push(ChunkPos::new(chunk.x + dx, chunk.z + dz));
        }
    }
    out
}

/// 世界状态：只读生成器 + 玩家改动。
pub struct WorldStore {
    base: FlatWorld,
    /// 改动过的方块。`None` 表示「被挖掉了（空气）」。
    ///
    /// 用 `Option<u32>` 而不是直接存 0，是为了区分「没改过」和「改成空气」——
    /// 虽然对读取没区别，但统计/调试时能看出玩家挖了多少方块。
    overrides: RwLock<HashMap<BlockPos, Option<u32>>>,
    /// 哪些区块被改动「污染」了，需要走逐方块查询的慢路径。
    ///
    /// 光照向四周外扩一格，所以改在区块边界的方块会连带污染邻居 ——
    /// 这里精确记账（只有贴着边界时才记邻居），不多不少。
    /// 没有这个集合的话，玩家改过一个方块之后**全世界**的区块生成都会慢一倍。
    dirty: RwLock<HashSet<ChunkPos>>,
}

impl WorldStore {
    pub fn new(seed: i64) -> Self {
        WorldStore {
            base: FlatWorld::new(seed),
            overrides: RwLock::new(HashMap::new()),
            dirty: RwLock::new(HashSet::new()),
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
        self.mark_dirty(pos);
        true
    }

    /// 把受这个方块影响的区块标记成「需要慢路径生成」。
    fn mark_dirty(&self, pos: BlockPos) {
        let mut dirty = self.dirty.write().unwrap();
        for chunk in chunks_affected_by(pos) {
            dirty.insert(chunk);
        }
    }

    /// 这个区块有没有被改动污染（决定生成时走快路径还是慢路径）。
    pub fn is_dirty(&self, pos: ChunkPos) -> bool {
        self.dirty.read().unwrap().contains(&pos)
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
    ///
    /// 两条路径：
    /// - **没被改过的区块**：直接走 [`FlatWorld`] 的纯函数路径，零哈希查找。
    ///   这是绝大多数情况（视距 8 时一个玩家要 289 块，改过的通常个位数）。
    /// - **改过的区块**：逐方块查改动表。整块只取一次读锁 —— 一个区块要查
    ///   十万次方块，每次都 `RwLock::read` 的话光锁开销就占一半。
    pub fn generate_chunk(&self, pos: ChunkPos) -> GeneratedChunk {
        if !self.is_dirty(pos) {
            return self.base.generate_chunk(pos);
        }
        let overrides = self.overrides.read().unwrap();
        self.base.generate_chunk_with(pos, |x, y, z| {
            match overrides.get(&BlockPos::new(x, y, z)) {
                Some(edited) => edited.unwrap_or(0),
                None => self.base.block_at(x, y, z),
            }
        })
    }

    /// 只算一个区块的天空光（不生成方块段、不算 heightmap）。
    ///
    /// 给「改方块之后补发 `light_update`」用：那时方块客户端已经有了，
    /// 只缺光照，没必要把整块重新编码一遍。
    ///
    /// 和 [`WorldStore::generate_chunk`] 一样带外扩一格 —— 否则补发的光和
    /// 整块下发时的光会不一致，客户端在边界看到跳变。
    pub fn sky_light(&self, pos: ChunkPos) -> SkyLight {
        let origin_x = pos.x * 16;
        let origin_z = pos.z * 16;
        // 整块只取一次读锁：光计算要读 12 万个方块，逐次加锁比计算本身还贵
        let overrides = self.overrides.read().unwrap();
        compute_sky_light_region(origin_x, origin_z, 1, |wx, y, wz| {
            let state = match overrides.get(&BlockPos::new(wx, y, wz)) {
                Some(edited) => edited.unwrap_or(0),
                None => self.base.block_at(wx, y, wz),
            };
            opacity_of_state(state)
        })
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

    // ---- 跨区块光照 ----

    /// 挖空地表 `x` 列，并在 `roof_x` 列上方盖石头当屋顶。
    ///
    /// 屋顶挡住天光，屋顶下的空气只能靠横向照明 —— 这正是跨区块传播的场景。
    fn carve_and_roof(w: &WorldStore, dug: std::ops::RangeInclusive<i32>, roof: std::ops::RangeInclusive<i32>) {
        let surface = w.surface_y();
        for x in dug {
            for z in 0..16 {
                w.break_block(BlockPos::new(x, surface, z));
            }
        }
        for x in roof {
            for z in 0..16 {
                w.place_block(BlockPos::new(x, surface + 1, z), stone());
            }
        }
    }

    #[test]
    fn light_leaks_one_block_in_from_the_neighbour_chunk() {
        let w = store();
        let surface = w.surface_y();
        // x=15 挖空但露天（光源），x=16..20 挖空且盖屋顶
        carve_and_roof(&w, 15..=20, 16..=20);

        let a = w.generate_chunk(ChunkPos::new(0, 0));
        let b = w.generate_chunk(ChunkPos::new(1, 0));

        assert_eq!(a.light.at(15, surface, 8), 15, "区块 0 最右一列露天，满光");
        assert_eq!(
            b.light.at(0, surface, 8),
            14,
            "屋顶下第一格靠隔壁区块的光照亮（15 - 1）"
        );
        assert_eq!(b.light.at(1, surface, 8), 13, "进来之后在本区块内继续衰减");
    }

    #[test]
    fn light_from_a_roofed_neighbour_is_not_seen() {
        // ⚠️ 已知限制：只外扩一格，所以「隔壁靠边那一格自己也是横向照亮的」看不见。
        // 这里区块 0 的 x=15 也被屋顶压着、靠 x=14 横向照亮（真实值 14），
        // 区块 1 只看得到 x=15 的天光列（0），于是 x=16 是黑的 —— 正确值应是 13。
        let w = store();
        let surface = w.surface_y();
        carve_and_roof(&w, 14..=20, 15..=20);

        let a = w.generate_chunk(ChunkPos::new(0, 0));
        let b = w.generate_chunk(ChunkPos::new(1, 0));

        assert_eq!(a.light.at(14, surface, 8), 15, "洞口在 x=14");
        assert_eq!(a.light.at(15, surface, 8), 14, "x=15 是靠横向照亮的");
        assert_eq!(
            b.light.at(0, surface, 8),
            0,
            "已知限制：外扩一格看不到「横向照亮」的边界格"
        );
    }

    #[test]
    fn flat_world_light_is_unaffected_by_padding() {
        // 没有任何改动时，外扩一格不能改变结果（否则每个区块都会莫名变亮/变暗）
        let w = store();
        let edited = w.generate_chunk(ChunkPos::new(3, 4));
        let base = w.base.generate_chunk(ChunkPos::new(3, 4));
        assert_eq!(edited.light.raw_values(), base.light.raw_values());
    }

    // ---- 脏区块名单 ----

    #[test]
    fn border_edit_dirties_the_neighbour_chunk_only() {
        let w = store();
        let surface = w.surface_y();
        // 区块 0 的最右一列（x=15）挖一格：邻居区块 1 靠边那一列的光会变
        w.break_block(BlockPos::new(15, surface, 8));

        assert!(w.is_dirty(ChunkPos::new(0, 0)), "自己一定脏");
        assert!(w.is_dirty(ChunkPos::new(1, 0)), "贴边改动必须连带邻居");
        assert!(!w.is_dirty(ChunkPos::new(2, 0)), "隔一个区块不受影响");
        assert!(!w.is_dirty(ChunkPos::new(0, 1)), "另一方向也不该被牵连");
    }

    #[test]
    fn corner_edit_dirties_the_diagonal_neighbour() {
        let w = store();
        let surface = w.surface_y();
        w.break_block(BlockPos::new(0, surface, 0)); // 区块 (0,0) 的左下角

        assert!(w.is_dirty(ChunkPos::new(0, 0)));
        assert!(w.is_dirty(ChunkPos::new(-1, 0)));
        assert!(w.is_dirty(ChunkPos::new(0, -1)));
        assert!(
            w.is_dirty(ChunkPos::new(-1, -1)),
            "斜邻居的 18×18 采样区在角上盖住这一格"
        );
        assert!(!w.is_dirty(ChunkPos::new(1, 1)), "对角的另一侧不受影响");
    }

    #[test]
    fn middle_edit_leaves_neighbours_clean() {
        let w = store();
        let surface = w.surface_y();
        w.break_block(BlockPos::new(8, surface, 8)); // 区块正中

        assert!(w.is_dirty(ChunkPos::new(0, 0)));
        assert!(
            !w.is_dirty(ChunkPos::new(1, 0)) && !w.is_dirty(ChunkPos::new(0, 1)),
            "中间列外扩一格也还在本区块内，不该脏邻居"
        );
    }

    #[test]
    fn chunks_affected_by_covers_corners() {
        // 区块角上的改动连**斜邻居**都要算上：斜邻居的 18×18 采样区在角上盖住它
        let mut affected = chunks_affected_by(BlockPos::new(0, 0, 0));
        affected.sort_by_key(|c| (c.x, c.z));
        assert_eq!(
            affected,
            vec![
                ChunkPos::new(-1, -1),
                ChunkPos::new(-1, 0),
                ChunkPos::new(0, -1),
                ChunkPos::new(0, 0),
            ]
        );

        // 中间列只有自己
        assert_eq!(chunks_affected_by(BlockPos::new(5, 0, 5)), vec![ChunkPos::new(0, 0)]);

        // 只在一条边上：两个
        let mut edge = chunks_affected_by(BlockPos::new(0, 0, 5));
        edge.sort_by_key(|c| (c.x, c.z));
        assert_eq!(edge, vec![ChunkPos::new(-1, 0), ChunkPos::new(0, 0)]);
    }

    #[test]
    fn sky_light_matches_the_light_inside_a_generated_chunk() {
        // 补发光照（只算光）和整块下发（顺带算光）必须完全一致，
        // 否则玩家挖方块后看到的光和重进视距后看到的光不一样。
        let w = store();
        let surface = w.surface_y();
        carve_and_roof(&w, 14..=20, 15..=20);

        for pos in [ChunkPos::new(0, 0), ChunkPos::new(1, 0)] {
            let chunk = w.generate_chunk(pos);
            let only_light = w.sky_light(pos);
            assert_eq!(chunk.light.raw_values(), only_light.raw_values(), "{pos:?}");
        }
    }
}
