//! 坐标类型与常量。
//!
//! 26.2 的世界高度是 -64..=319（384 格），即 24 个 section，加上下方/上方各一层。

/// 单个 section 的边长（16）。
pub const SECTION_HEIGHT: i32 = 16;
/// 最低 section 的 Y 下标（世界最低 y=-64 → section -4）。
pub const MIN_SECTION_Y: i32 = -4;
/// section 数量（24）。
pub const SECTION_COUNT: i32 = 24;
/// 世界最低 y。
pub const MIN_Y: i32 = MIN_SECTION_Y * SECTION_HEIGHT;
/// 世界最高 y（含）。
pub const MAX_Y: i32 = MIN_Y + SECTION_COUNT * SECTION_HEIGHT - 1;

/// 方块坐标。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        BlockPos { x, y, z }
    }

    /// 所在区块坐标（向下取整除法，负数也对）。
    pub const fn chunk(self) -> ChunkPos {
        ChunkPos::new(self.x >> 4, self.z >> 4)
    }

    /// 所在 section 坐标。
    pub const fn section(self) -> SectionPos {
        SectionPos::new(self.x >> 4, self.y >> 4, self.z >> 4)
    }

    /// 区块内的局部坐标（0..16）。
    pub const fn local_x(self) -> u8 {
        (self.x & 15) as u8
    }

    pub const fn local_z(self) -> u8 {
        (self.z & 15) as u8
    }

    /// section 内的局部 Y（0..16）。
    pub const fn local_y(self) -> u8 {
        (self.y & 15) as u8
    }

    /// section 内的一维下标 `(y*16 + z)*16 + x`。
    pub const fn section_index(self) -> usize {
        ((self.local_y() as usize) * 256) + ((self.local_z() as usize) * 16) + self.local_x() as usize
    }

    /// 按分量偏移。
    pub const fn offset(self, dx: i32, dy: i32, dz: i32) -> BlockPos {
        BlockPos::new(self.x + dx, self.y + dy, self.z + dz)
    }

    /// 沿某个方向走一格。
    pub const fn relative(self, dir: Direction) -> BlockPos {
        let (dx, dy, dz) = dir.offset();
        self.offset(dx, dy, dz)
    }
}

/// 区块坐标（区块 = 16×16 的水平柱）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ChunkPos {
    pub x: i32,
    pub z: i32,
}

impl ChunkPos {
    pub const fn new(x: i32, z: i32) -> Self {
        ChunkPos { x, z }
    }

    /// 区块的列打包值（协议里 `ClientboundChunkBatch*` / 区块坐标用 long 打包）。
    pub const fn to_long(self) -> i64 {
        ((self.x as i64) & 0xffff_ffff) | (((self.z as i64) & 0xffff_ffff) << 32)
    }

    /// 切比雪夫距离（用于视距裁剪）。
    pub fn distance(self, other: ChunkPos) -> i32 {
        (self.x - other.x).abs().max((self.z - other.z).abs())
    }
}

/// Section 坐标（16×16×16 的子块）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SectionPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl SectionPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        SectionPos { x, y, z }
    }

    pub const fn origin(self) -> BlockPos {
        BlockPos::new(self.x << 4, self.y << 4, self.z << 4)
    }
}

/// 六个方向。序号与 MC 的 `Direction` 枚举一致（Down=0 … East=5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Direction {
    Down = 0,
    Up = 1,
    North = 2,
    South = 3,
    West = 4,
    East = 5,
}

impl Direction {
    pub const ALL: [Direction; 6] = [
        Direction::Down,
        Direction::Up,
        Direction::North,
        Direction::South,
        Direction::West,
        Direction::East,
    ];

    /// 单位偏移。
    pub const fn offset(self) -> (i32, i32, i32) {
        match self {
            Direction::Down => (0, -1, 0),
            Direction::Up => (0, 1, 0),
            Direction::North => (0, 0, -1),
            Direction::South => (0, 0, 1),
            Direction::West => (-1, 0, 0),
            Direction::East => (1, 0, 0),
        }
    }

    pub const fn opposite(self) -> Direction {
        match self {
            Direction::Down => Direction::Up,
            Direction::Up => Direction::Down,
            Direction::North => Direction::South,
            Direction::South => Direction::North,
            Direction::West => Direction::East,
            Direction::East => Direction::West,
        }
    }

    /// 6 个方向里，除 `self` 之外的另外 5 个（BFS 用）。
    pub fn others(self) -> impl Iterator<Item = Direction> {
        Self::ALL.into_iter().filter(move |d| *d != self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_height_constants() {
        assert_eq!(MIN_Y, -64);
        assert_eq!(MAX_Y, 319);
        assert_eq!(SECTION_COUNT, 24);
        assert_eq!(MIN_SECTION_Y, -4);
    }

    #[test]
    fn chunk_of_negative_coords_floors() {
        assert_eq!(BlockPos::new(-1, 0, -1).chunk(), ChunkPos::new(-1, -1));
        assert_eq!(BlockPos::new(-16, 0, -16).chunk(), ChunkPos::new(-1, -1));
        assert_eq!(BlockPos::new(-17, 0, -17).chunk(), ChunkPos::new(-2, -2));
        assert_eq!(BlockPos::new(15, 0, 15).chunk(), ChunkPos::new(0, 0));
    }

    #[test]
    fn local_coords_are_positive_even_negative_world() {
        let p = BlockPos::new(-1, -65, -17);
        assert_eq!(p.local_x(), 15);
        assert_eq!(p.local_y(), 15);
        assert_eq!(p.local_z(), 15);
    }

    #[test]
    fn section_index_layout_is_y_z_x() {
        // MC 的 section 内部索引 = (y * 16 + z) * 16 + x
        assert_eq!(BlockPos::new(0, 0, 0).section_index(), 0);
        assert_eq!(BlockPos::new(1, 0, 0).section_index(), 1);
        assert_eq!(BlockPos::new(0, 0, 1).section_index(), 16);
        assert_eq!(BlockPos::new(0, 1, 0).section_index(), 256);
        assert_eq!(BlockPos::new(15, 15, 15).section_index(), 4095);
    }

    #[test]
    fn chunk_long_packing() {
        assert_eq!(ChunkPos::new(1, 0).to_long(), 1);
        assert_eq!(ChunkPos::new(0, 1).to_long(), 1i64 << 32);
        // 负坐标按无符号补码塞进低/高 32 位
        assert_eq!(ChunkPos::new(-1, 0).to_long(), 0xffff_ffff);
    }

    #[test]
    fn direction_opposites_are_involutive() {
        for d in Direction::ALL {
            assert_eq!(d.opposite().opposite(), d);
        }
        assert_eq!(Direction::Up.opposite(), Direction::Down);
    }

    #[test]
    fn direction_offsets_are_unit_vectors() {
        for d in Direction::ALL {
            let (x, y, z) = d.offset();
            assert_eq!(x.abs() + y.abs() + z.abs(), 1, "{d:?} 不是单位向量");
        }
    }

    #[test]
    fn others_yields_five() {
        assert_eq!(Direction::Up.others().count(), 5);
        assert!(!Direction::Up.others().any(|d| d == Direction::Up));
    }

    #[test]
    fn chunk_distance_is_chebyshev() {
        let a = ChunkPos::new(0, 0);
        assert_eq!(a.distance(ChunkPos::new(3, 4)), 4);
        assert_eq!(a.distance(ChunkPos::new(-2, 1)), 2);
    }
}
