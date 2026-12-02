//! Alloy 世界层：方块表、区块编码、光照、超平坦生成、配置阶段注册表数据。

pub mod chunk;
pub mod generated_blocks;
pub mod generated_config_frames;
pub mod generated_items;
pub mod light;
pub mod store;
pub mod world;

pub use chunk::{Section, SECTION_VOLUME};
pub use generated_blocks::{block_of_state, first_state, BlockDef, BLOCKS, STATE_COUNT};
pub use generated_items::{find as find_item, item, places_block, ItemDef, ITEMS, ITEM_COUNT};
pub use light::{compute_sky_light, compute_sky_light_region, SkyLight, LIGHT_LAYERS};
pub use store::{chunks_affected_by, WorldStore};
pub use world::{sky_light_data, FlatWorld, GeneratedChunk};

use alloy_proto::packets::config;
use alloy_proto::Writer;

/// 品牌字符串（显示在客户端 F3 的 "Vanilla" 位置）。
pub const BRAND: &str = "alloy";

/// 配置阶段要下发的全部包，顺序与官方一致：
/// 品牌 → 特性开关 → known packs 协商 → 注册表 ×29 → 标签。
///
/// 品牌包是我们自己造的，其余都是抓包得到的官方数据（见 `generated_config_frames`）。
pub fn config_packets() -> Vec<Vec<u8>> {
    let mut out = Vec::with_capacity(generated_config_frames::CONFIG_FRAMES.len());

    // 自己的品牌包
    let mut data = Writer::new();
    data.string(BRAND);
    let mut w = Writer::new();
    config::write_custom_payload(&mut w, "minecraft:brand", data.as_slice());
    out.push(w.into_vec());

    for frame in generated_config_frames::CONFIG_FRAMES {
        if frame.name == "custom_payload" {
            continue; // 已用我们自己的品牌替换
        }
        out.push(frame.payload.to_vec());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_packets_start_with_brand() {
        let packets = config_packets();
        assert!(!packets.is_empty());
        assert_eq!(packets[0][0] as i32, alloy_proto::ids::ID_CFG_CUSTOM_PAYLOAD);
        let mut r = alloy_proto::Reader::new(&packets[0][1..]);
        assert_eq!(r.string(64).unwrap(), "minecraft:brand");
        assert_eq!(r.string(64).unwrap(), BRAND);
    }

    #[test]
    fn config_packets_contain_29_registries() {
        let packets = config_packets();
        let registries = packets
            .iter()
            .filter(|p| p[0] as i32 == alloy_proto::ids::ID_CFG_REGISTRY_DATA)
            .count();
        assert_eq!(registries, 29, "官方 26.2 在配置阶段下发 29 个注册表");
    }

    #[test]
    fn config_packets_end_with_tags() {
        let packets = config_packets();
        let last = packets.last().unwrap();
        assert_eq!(last[0] as i32, alloy_proto::ids::ID_CFG_UPDATE_TAGS);
    }

    #[test]
    fn config_packets_have_known_packs_before_registries() {
        let packets = config_packets();
        let known = packets
            .iter()
            .position(|p| p[0] as i32 == alloy_proto::ids::ID_CFG_SELECT_KNOWN_PACKS)
            .expect("必须有 select_known_packs");
        let first_registry = packets
            .iter()
            .position(|p| p[0] as i32 == alloy_proto::ids::ID_CFG_REGISTRY_DATA)
            .expect("必须有 registry_data");
        assert!(known < first_registry, "known packs 协商必须在注册表之前");
    }
}
