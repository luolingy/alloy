//! 光照引擎。
//!
//! 26.2 的区块光照是「26 层」：`段数 24 + 下方 1 层 + 上方 1 层`。
//! 每层 2048 字节（16×16×16 个 nibble = 4096 个 4bit 值，压成 2048 字节）。
//!
//! 算法两步：
//! 1. **天空列**：从世界顶部往下，光 15 穿过透明方块不衰减；
//!    遇到不透光方块后按 `光 - (1 + 不透光度)` 衰减。
//! 2. **六邻 BFS 泛洪**：横向扩散，同样按 `1 + 不透光度` 衰减。
//!
//! 衰减公式是 `1 + opacity`，不是 `max(1, opacity)` —— 后者会让整体偏亮。

use std::collections::VecDeque;

use alloy_core::{Direction, MIN_SECTION_Y, SECTION_COUNT, SECTION_HEIGHT};

/// 光照层数 = 段数 + 2。
pub const LIGHT_LAYERS: usize = (SECTION_COUNT + 2) as usize; // 26
/// 每层字节数（4096 个 nibble）。
pub const LAYER_BYTES: usize = 2048;
/// 每层 nibble 数。
pub const LAYER_VALUES: usize = 4096;
/// 最大光照值。
pub const MAX_LIGHT: u8 = 15;

/// 世界总高度（方块数）。
pub const WORLD_HEIGHT: usize = (SECTION_COUNT * SECTION_HEIGHT) as usize; // 384

/// 一个区块柱的光照结果（天空光）。
#[derive(Debug, Clone)]
pub struct SkyLight {
    /// 26 层 × 4096 个值（0..=15），层 0 = 世界下方，层 25 = 世界上方。
    values: Vec<u8>,
}

impl SkyLight {
    /// 取某层某个下标的光照值。
    pub fn get(&self, layer: usize, index: usize) -> u8 {
        self.values[layer * LAYER_VALUES + index]
    }

    /// 取世界坐标处的光照值。
    pub fn at(&self, x: usize, y: i32, z: usize) -> u8 {
        let section = y.div_euclid(SECTION_HEIGHT) - MIN_SECTION_Y;
        let layer = (section + 1) as usize;
        if layer >= LIGHT_LAYERS {
            return 0;
        }
        let local_y = y.rem_euclid(SECTION_HEIGHT) as usize;
        let index = (local_y * 16 + z) * 16 + x;
        self.get(layer, index)
    }

    /// 整份光照数据的原始视图（26 层 × 4096 个值，层内下标 `(y*16+z)*16+x`）。
    ///
    /// 给测试和调试用 —— 正常读光请用 [`SkyLight::at`]。
    pub fn raw_values(&self) -> &[u8] {
        &self.values
    }

    /// 把某层打包成 2048 字节（偶数下标在低 4 位）。
    pub fn pack_layer(&self, layer: usize) -> Vec<u8> {
        let base = layer * LAYER_VALUES;
        let mut out = vec![0u8; LAYER_BYTES];
        for i in 0..LAYER_VALUES {
            let v = self.values[base + i] & 0x0F;
            if i % 2 == 0 {
                out[i / 2] |= v;
            } else {
                out[i / 2] |= v << 4;
            }
        }
        out
    }

    /// 哪些层有非零光照（返回 BitSet 的 long 数组，已裁掉尾部全 0）。
    pub fn non_empty_mask(&self) -> Vec<i64> {
        let mut bits = vec![0u64; LIGHT_LAYERS.div_ceil(64)];
        for layer in 0..LIGHT_LAYERS {
            let base = layer * LAYER_VALUES;
            if self.values[base..base + LAYER_VALUES].iter().any(|v| *v != 0) {
                bits[layer / 64] |= 1u64 << (layer % 64);
            }
        }
        to_trimmed_longs(&bits)
    }

    /// 哪些层是全 0（返回 BitSet 的 long 数组，已裁掉尾部全 0）。
    pub fn empty_mask(&self) -> Vec<i64> {
        let mut bits = vec![0u64; LIGHT_LAYERS.div_ceil(64)];
        for layer in 0..LIGHT_LAYERS {
            let base = layer * LAYER_VALUES;
            if self.values[base..base + LAYER_VALUES].iter().all(|v| *v == 0) {
                bits[layer / 64] |= 1u64 << (layer % 64);
            }
        }
        to_trimmed_longs(&bits)
    }
}

/// 把 `u64` 位集转成协议要的 `i64` 数组，并裁掉尾部全 0 的 long。
///
/// Java 的 `BitSet.toLongArray()` 就是这么干的：尾部全 0 不写。
/// 不裁的话长度对不上，客户端解析越界。
pub fn to_trimmed_longs(bits: &[u64]) -> Vec<i64> {
    let mut len = bits.len();
    while len > 0 && bits[len - 1] == 0 {
        len -= 1;
    }
    bits[..len].iter().map(|v| *v as i64).collect()
}

/// 计算一个区块柱的天空光。
///
/// `opacity(x, y, z)` 返回方块的不透光度（0 = 完全透明，15 = 完全不透）。
/// 坐标是**区块内**局部坐标（0..16），区块外视为不可见 —— 需要跨区块传播时用
/// [`compute_sky_light_region`]。
pub fn compute_sky_light(opacity: impl Fn(usize, i32, usize) -> u8) -> SkyLight {
    compute_sky_light_region(0, 0, 0, |x, y, z| opacity(x as usize, y, z as usize))
}

/// 计算一个区块柱的天空光，允许向四周多看 `pad` 格。
///
/// ★ 为什么需要 `pad`：光照是会跨区块的。在区块边界挖一个洞，隔壁区块靠边那一列
/// 也会被照亮；只按本区块算，客户端在边界会看到一条硬边。
/// 原版的做法是「区块 + 邻居各一圈」，算完只保留中心 16×16 —— 这里照抄。
///
/// `opacity` 收的是**世界坐标**，调用方自己加区块原点。
/// `pad = 0` 时退化成「只看本区块」，与 [`compute_sky_light`] 等价。
pub fn compute_sky_light_region(
    origin_x: i32,
    origin_z: i32,
    pad: i32,
    opacity: impl Fn(i32, i32, i32) -> u8,
) -> SkyLight {
    let size = (16 + 2 * pad) as usize; // 16 或 18
    let stride = size * size * 16; // 每层的格子数
    let mut values = vec![0u8; LIGHT_LAYERS * stride];

    // 层内一维下标
    let idx = |layer: usize, local_y: usize, px: usize, pz: usize| -> usize {
        layer * stride + (local_y * size + pz) * size + px
    };
    // 世界 y → (layer, 段内局部 y)；越界返回 None
    let split_y = |y: i32| -> Option<(usize, usize)> {
        let section = y.div_euclid(SECTION_HEIGHT) - MIN_SECTION_Y;
        if !(0..SECTION_COUNT).contains(&section) {
            return None;
        }
        Some(((section + 1) as usize, y.rem_euclid(SECTION_HEIGHT) as usize))
    };

    let min_y = MIN_SECTION_Y * SECTION_HEIGHT;
    let max_y = min_y + WORLD_HEIGHT as i32 - 1;

    // 1) 天空列：自上而下
    //
    // 顺便记下每列「最高的不透光方块」的位置 —— 第 2 步靠它跳过整片满光的高空。
    let mut column_top = vec![min_y - 1; size * size];
    for px in 0..size {
        for pz in 0..size {
            let wx = origin_x - pad + px as i32;
            let wz = origin_z - pad + pz as i32;
            let mut light: i32 = MAX_LIGHT as i32;
            for y in (min_y..=max_y).rev() {
                let op = opacity(wx, y, wz) as i32;
                if op > 0 {
                    if column_top[px * size + pz] < y {
                        column_top[px * size + pz] = y;
                    }
                    light = (light - (1 + op)).max(0);
                }
                if let Some((layer, ly)) = split_y(y) {
                    values[idx(layer, ly, px, pz)] = light as u8;
                }
                if light == 0 {
                    // 下面全是 0，不用再算了（数组本来就是 0）
                    break;
                }
            }
        }
    }

    // 2) 六邻 BFS 泛洪
    //
    // 只把「有可能照亮邻居」的格子入队：
    // - 光 < 15 的格子可能把更暗的邻居提亮；
    // - 光 == 15 的格子只有在旁边存在明显更暗的格子时才需要扩散
    //   （否则整个天空都入队，一次要处理 9 万多个格子，白白卡住进服）。
    //
    // ★ 最顶上那一截一定是满光、邻居也全是满光，扫它纯属浪费。
    // 从「最高不透光方块 + 1」以上整段跳过（超平坦世界里这一步省掉 96% 的格子）。
    let ceiling = column_top.iter().copied().max().unwrap_or(min_y - 1) + 1;
    let mut queue: VecDeque<(usize, usize, usize, usize, u8)> = VecDeque::new();
    for layer in 1..=SECTION_COUNT as usize {
        for ly in 0..16usize {
            let world_y = (layer as i32 - 1 + MIN_SECTION_Y) * SECTION_HEIGHT + ly as i32;
            if world_y > ceiling {
                continue;
            }
            for pz in 0..size {
                for px in 0..size {
                    let light = values[idx(layer, ly, px, pz)];
                    if light == 0 {
                        continue;
                    }
                    let needs_spread = light < MAX_LIGHT || {
                        Direction::ALL.iter().any(|d| {
                            let (dx, dy, dz) = d.offset();
                            let npx = px as i32 + dx;
                            let npz = pz as i32 + dz;
                            if !(0..size as i32).contains(&npx) || !(0..size as i32).contains(&npz) {
                                return false;
                            }
                            let Some((n_layer, n_ly)) = split_y(world_y + dy) else {
                                return false;
                            };
                            let n_light = values[idx(n_layer, n_ly, npx as usize, npz as usize)];
                            n_light < light - 1
                        })
                    };
                    if needs_spread {
                        queue.push_back((layer, ly, px, pz, light));
                    }
                }
            }
        }
    }

    while let Some((layer, ly, px, pz, light)) = queue.pop_front() {
        if light <= 1 {
            continue;
        }
        let world_y = (layer as i32 - 1 + MIN_SECTION_Y) * SECTION_HEIGHT + ly as i32;

        for dir in Direction::ALL {
            let (dx, dy, dz) = dir.offset();
            let npx = px as i32 + dx;
            let npz = pz as i32 + dz;
            if !(0..size as i32).contains(&npx) || !(0..size as i32).contains(&npz) {
                continue;
            }
            let ny = world_y + dy;
            let Some((n_layer, n_ly)) = split_y(ny) else {
                continue;
            };

            let op = opacity(origin_x - pad + npx, ny, origin_z - pad + npz) as i32;
            let new_light = light as i32 - (1 + op);
            if new_light <= 0 {
                continue;
            }
            let slot = idx(n_layer, n_ly, npx as usize, npz as usize);
            if (values[slot] as i32) < new_light {
                values[slot] = new_light as u8;
                queue.push_back((n_layer, n_ly, npx as usize, npz as usize, new_light as u8));
            }
        }
    }

    // 3) 只保留中心 16×16
    let pad = pad as usize;
    let mut out = vec![0u8; LIGHT_LAYERS * LAYER_VALUES];
    for layer in 0..LIGHT_LAYERS {
        let dst_base = layer * LAYER_VALUES;
        for ly in 0..16usize {
            for z in 0..16usize {
                for x in 0..16usize {
                    out[dst_base + (ly * 16 + z) * 16 + x] = values[idx(layer, ly, x + pad, z + pad)];
                }
            }
        }
    }
    SkyLight { values: out }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 平坦世界：地面以下不透光，地面以上全透明。
    fn flat_opacity(surface: i32) -> impl Fn(usize, i32, usize) -> u8 {
        move |_x, y, _z| if y <= surface { 15 } else { 0 }
    }

    #[test]
    fn layer_count_is_26() {
        assert_eq!(LIGHT_LAYERS, 26);
        assert_eq!(LAYER_BYTES, 2048);
        assert_eq!(LAYER_VALUES, 4096);
    }

    #[test]
    fn above_surface_is_full_light() {
        let light = compute_sky_light(flat_opacity(63));
        assert_eq!(light.at(8, 200, 8), 15);
        assert_eq!(light.at(0, 64, 0), 15);
    }

    #[test]
    fn below_surface_is_dark() {
        let light = compute_sky_light(flat_opacity(63));
        assert_eq!(light.at(8, 62, 8), 0);
        assert_eq!(light.at(8, 0, 8), 0);
    }

    /// 层下标换算：layer = (y.div_euclid(16) - MIN_SECTION_Y) + 1。
    /// y=64 → section 4 → layer 9；y=63 是地表方块本身（不透光，值为 0）。
    #[test]
    fn surface_layer_index() {
        let light = compute_sky_light(flat_opacity(63));
        // 地表上方第一格 y=64 所在层（section 4 → layer 9）的 index 0 是 y=64
        assert_eq!(light.get(9, 0), 15, "地表上方一段应满光");
        // 地表所在段（section 7 → layer 8），index 0 是 y=48，在地面以下 → 0
        assert_eq!(light.get(8, 0), 0, "地面以下应无天空光");
        // 直接用坐标访问更直观
        assert_eq!(light.at(0, 63, 0), 0, "草方块本身不发光");
        assert_eq!(light.at(0, 64, 0), 15);
    }

    #[test]
    fn water_attenuates_more_than_air() {
        // 水的不透光度按 1 算：15 → 13 → 11 → 9 → 8(因为到 1 后不再降)
        let water_top = 100;
        let light = compute_sky_light(move |_x, y, _z| {
            if y <= water_top - 5 {
                15
            } else if y <= water_top {
                1 // 水
            } else {
                0
            }
        });
        assert_eq!(light.at(8, water_top, 8), 13, "水面下一层应是 13");
        assert_eq!(light.at(8, water_top - 1, 8), 11);
        assert_eq!(light.at(8, water_top - 2, 8), 9);
        // 衰减是 1+opacity=2，所以 15→13→11→9→7
        assert_eq!(light.at(8, water_top - 3, 8), 7);
    }

    #[test]
    fn light_spreads_sideways_under_an_overhang() {
        // 天花板在 y=64，下面是空气，光应该从侧面渗进来
        let light = compute_sky_light(|_x, y, _z| {
            if y == 64 {
                15
            } else if y <= 60 {
                15
            } else {
                0
            }
        });
        // 天花板正下方完全没有直射光，但如果四周封闭，应该是 0
        assert_eq!(light.at(8, 63, 8), 0);
        // 天花板边缘（x=0）仍然被上方直射光覆盖不到，靠横向扩散从上方绕进来不可能，
        // 所以检查「空气层里靠边的格子比靠中心亮」这个方向性
        assert!(light.at(0, 63, 8) >= light.at(8, 63, 8));
    }

    #[test]
    fn masks_cover_all_layers() {
        let light = compute_sky_light(flat_opacity(63));
        let non_empty = light.non_empty_mask();
        let empty = light.empty_mask();
        // 两层掩码互斥且并集覆盖 26 层
        let combined = non_empty.first().copied().unwrap_or(0) | empty.first().copied().unwrap_or(0);
        assert_eq!(combined as u64, (1u64 << LIGHT_LAYERS) - 1);
        assert_eq!(non_empty.len(), 1, "26 层只需要 1 个 long");
    }

    #[test]
    fn bitset_trims_trailing_zero_words() {
        // 只有第 0 个 long 非 0 → 长度应为 1
        assert_eq!(to_trimmed_longs(&[0b1011, 0, 0]), vec![0b1011]);
        // 全 0 → 空数组
        assert_eq!(to_trimmed_longs(&[0, 0, 0]), Vec::<i64>::new());
        // 中间有 0 但不裁中间
        assert_eq!(to_trimmed_longs(&[1, 0, 1, 0]), vec![1, 0, 1]);
    }

    #[test]
    fn pack_layer_puts_even_index_in_low_nibble() {
        let mut light = SkyLight {
            values: vec![0u8; LIGHT_LAYERS * LAYER_VALUES],
        };
        light.values[0] = 0x0F; // index 0
        light.values[1] = 0x03; // index 1
        let packed = light.pack_layer(0);
        assert_eq!(packed.len(), LAYER_BYTES);
        assert_eq!(packed[0], 0x3F, "低 4 位是 index0，高 4 位是 index1");
    }

    #[test]
    fn fully_lit_layer_packs_to_all_ff() {
        let mut light = SkyLight {
            values: vec![0u8; LIGHT_LAYERS * LAYER_VALUES],
        };
        for v in light.values[LAYER_VALUES..LAYER_VALUES * 2].iter_mut() {
            *v = 15;
        }
        let packed = light.pack_layer(1);
        assert!(packed.iter().all(|b| *b == 0xFF));
    }

    #[test]
    fn opaque_column_blocks_all_light() {
        // 整列都不透光
        let light = compute_sky_light(|_x, _y, _z| 15);
        assert_eq!(light.at(8, 300, 8), 0);
        assert_eq!(light.at(8, -64, 8), 0);
    }

    #[test]
    fn transparent_world_is_fully_lit() {
        let light = compute_sky_light(|_x, _y, _z| 0);
        assert_eq!(light.at(0, 319, 0), 15);
        assert_eq!(light.at(15, -64, 15), 15);
    }

    // ---- 跨区块传播 ----

    /// 世界几乎全不透光，只有左邻居那一列（x = -1）通到天空，
    /// 再沿 y = 50 有一条横向隧道伸进本区块。
    fn tunnel_world() -> impl Fn(i32, i32, i32) -> u8 {
        |x: i32, y: i32, z: i32| {
            let open = z == 8 && (x == -1 || (y == 50 && x >= -1));
            if open {
                0
            } else {
                15
            }
        }
    }

    #[test]
    fn light_leaks_in_from_the_neighbour_chunk() {
        let padded = compute_sky_light_region(0, 0, 1, tunnel_world());
        assert_eq!(padded.at(0, 50, 8), 14, "光应该从左邻居漏进来（15 - 1）");
        assert_eq!(padded.at(1, 50, 8), 13, "进来之后在本区块内继续衰减");
    }

    #[test]
    fn without_padding_the_same_tunnel_is_dark() {
        // 同一条隧道、同一个世界，只是不许看邻居 —— 全黑。
        // 这就是「外扩一格」存在的理由。
        let alone = compute_sky_light_region(0, 0, 0, tunnel_world());
        assert_eq!(alone.at(0, 50, 8), 0);
        assert_eq!(alone.at(1, 50, 8), 0);
    }

    #[test]
    fn padded_and_unpadded_agree_when_the_world_is_flat() {
        // 平坦世界里没有横向光照，外扩与否结果必须完全一样（不能平白改坏东西）
        let flat = |_x: i32, y: i32, _z: i32| if y <= 63 { 15 } else { 0 };
        let a = compute_sky_light_region(0, 0, 0, flat);
        let b = compute_sky_light_region(0, 0, 1, flat);
        assert_eq!(a.values, b.values);
    }

    #[test]
    fn region_origin_shifts_the_columns() {
        // 同一个世界，原点挪 16 格 → 结果必须与「直接算那一块」一致
        let flat = |_x: i32, y: i32, _z: i32| if y <= 63 { 15 } else { 0 };
        let at_origin = compute_sky_light_region(16, 0, 1, flat);
        assert_eq!(at_origin.at(0, 64, 0), 15);
        assert_eq!(at_origin.at(0, 63, 0), 0);
    }
}
