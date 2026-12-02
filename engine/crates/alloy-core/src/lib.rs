//! Alloy 引擎的基础类型层：方块状态 ID、坐标、UUID、方向。
//!
//! 这一层**不依赖任何其他 crate**，也不做 IO，方便在协议层和世界层之间共享。

pub mod md5;
pub mod pos;
pub mod uuid;

pub use pos::{
    BlockPos, ChunkPos, Direction, SectionPos, MAX_Y, MIN_SECTION_Y, MIN_Y, SECTION_COUNT,
    SECTION_HEIGHT,
};
pub use uuid::Uuid;

/// 方块状态（block state）的全局 ID。
///
/// 26.2 的方块状态总数是 32366（`0..=32365`），模组方块从 [`MOD_BLOCK_BASE`] 起分配。
/// 这个值必须与 Java 侧 `GeneratedBlocks` 完全一致，由 `tools/mcdata/gen-java-blocks.mjs` 派生。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockStateId(pub u32);

impl BlockStateId {
    /// 空气。
    pub const AIR: BlockStateId = BlockStateId(0);

    /// 官方方块状态数量（`0..32366`）。
    pub const VANILLA_COUNT: u32 = 32366;

    pub const fn new(id: u32) -> Self {
        BlockStateId(id)
    }

    pub const fn is_air(self) -> bool {
        self.0 == 0
    }

    /// 是否为模组方块（ID 从 32366 起）。
    pub const fn is_modded(self) -> bool {
        self.0 >= Self::VANILLA_COUNT
    }
}

/// 模组方块的 ID 起点（官方 `0..32365` 之后）。
pub const MOD_BLOCK_BASE: u32 = BlockStateId::VANILLA_COUNT;

/// 区块边长（16）。
pub const CHUNK_SIZE: usize = 16;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_count_matches_26_2() {
        // 26.2 的方块状态总数，抓包/注册表实测 32366。
        assert_eq!(BlockStateId::VANILLA_COUNT, 32366);
        assert_eq!(MOD_BLOCK_BASE, 32366);
    }

    #[test]
    fn modded_boundary() {
        assert!(!BlockStateId(32365).is_modded());
        assert!(BlockStateId(32366).is_modded());
    }

    #[test]
    fn air_is_zero() {
        assert!(BlockStateId::AIR.is_air());
        assert!(!BlockStateId(1).is_air());
    }
}
