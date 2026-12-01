//! Play 阶段。
//!
//! ★ 注意 `ClientboundLoginPacket` 尾部字段序（26.2 实测）：
//! `… commonPlayerSpawnInfo` → `onlineMode` → `enforcesSecureChat`。
//! 之前写反了；两者都 false 时字节相同，所以这个错位一直没暴露。

use alloy_core::{BlockPos, ChunkPos};

use crate::ids::{
    ID_PLAY_DISCONNECT, ID_PLAY_GAME_EVENT, ID_PLAY_KEEP_ALIVE, ID_PLAY_LEVEL_CHUNK_WITH_LIGHT,
    ID_PLAY_LOGIN, ID_PLAY_PLAYER_ABILITIES, ID_PLAY_PLAYER_POSITION, ID_PLAY_SET_CHUNK_CACHE_CENTER,
    ID_PLAY_SET_CHUNK_CACHE_RADIUS, ID_PLAY_SET_DEFAULT_SPAWN_POSITION, ID_PLAY_SET_HELD_SLOT,
    ID_PLAY_SET_TIME, ID_PLAY_SYSTEM_CHAT,
};
use crate::writer::Writer;

/// `CommonPlayerSpawnInfo`。
#[derive(Debug, Clone)]
pub struct SpawnInfo {
    /// 维度类型在 `minecraft:dimension_type` 注册表里的下标（重放抓包数据时 overworld = 0）。
    pub dimension_type: i32,
    /// 维度 key，如 `minecraft:overworld`。
    pub dimension: String,
    pub seed: i64,
    /// 0=生存 1=创造 2=冒险 3=旁观。
    pub game_type: u8,
    /// 上一个游戏模式，`-1` 表示无。
    pub previous_game_type: i8,
    pub is_debug: bool,
    pub is_flat: bool,
    /// 上次死亡位置，None 写 false。
    pub has_last_death_location: bool,
    pub portal_cooldown: i32,
    pub sea_level: i32,
}

impl Default for SpawnInfo {
    fn default() -> Self {
        SpawnInfo {
            dimension_type: 0,
            dimension: "minecraft:overworld".into(),
            seed: 0,
            game_type: 1,
            previous_game_type: -1,
            is_debug: false,
            is_flat: true,
            has_last_death_location: false,
            portal_cooldown: 0,
            sea_level: 63,
        }
    }
}

impl SpawnInfo {
    fn write(&self, w: &mut Writer) {
        w.varint(self.dimension_type);
        w.string(&self.dimension);
        w.i64(self.seed);
        w.u8(self.game_type);
        w.i8(self.previous_game_type);
        w.bool(self.is_debug);
        w.bool(self.is_flat);
        w.bool(self.has_last_death_location); // Optional<GlobalPos>
        w.varint(self.portal_cooldown);
        w.varint(self.sea_level);
    }
}

/// `clientbound/login`（0x30）：进入世界的第一个包。
#[allow(clippy::too_many_arguments)]
pub fn write_login(
    w: &mut Writer,
    player_id: i32,
    hardcore: bool,
    levels: &[&str],
    max_players: i32,
    chunk_radius: i32,
    simulation_distance: i32,
    reduced_debug_info: bool,
    show_death_screen: bool,
    do_limited_crafting: bool,
    spawn: &SpawnInfo,
    online_mode: bool,
    enforces_secure_chat: bool,
) {
    w.varint(ID_PLAY_LOGIN);
    w.i32(player_id);
    w.bool(hardcore);
    w.varint(levels.len() as i32);
    for l in levels {
        w.string(l);
    }
    w.varint(max_players);
    w.varint(chunk_radius);
    w.varint(simulation_distance);
    w.bool(reduced_debug_info);
    w.bool(show_death_screen);
    w.bool(do_limited_crafting);
    spawn.write(w);
    w.bool(online_mode);
    w.bool(enforces_secure_chat);
}

/// `clientbound/player_position`（0x47）：绝对传送。
///
/// `relatives` 是 4 字节位掩码（`Relative.SET_STREAM_CODEC` = INT），
/// 全 0 表示全部取绝对值。
pub fn write_player_position(
    w: &mut Writer,
    teleport_id: i32,
    pos: (f64, f64, f64),
    delta: (f64, f64, f64),
    y_rot: f32,
    x_rot: f32,
    relatives: i32,
) {
    w.varint(ID_PLAY_PLAYER_POSITION);
    w.varint(teleport_id);
    w.f64(pos.0);
    w.f64(pos.1);
    w.f64(pos.2);
    w.f64(delta.0);
    w.f64(delta.1);
    w.f64(delta.2);
    w.f32(y_rot);
    w.f32(x_rot);
    w.i32(relatives);
}

/// 游戏事件类型（`ClientboundGameEventPacket.Type`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GameEvent {
    NoRespawnBlockAvailable = 0,
    BeginRaining = 1,
    EndRaining = 2,
    ChangeGameMode = 3,
    WinGame = 4,
    DemoEvent = 5,
    ArrowHitPlayer = 6,
    RainLevelChange = 7,
    ThunderLevelChange = 8,
    PlayPufferfishSound = 9,
    PlayElderGuardianMobAppearance = 10,
    EnableRespawnScreen = 11,
    LimitedCrafting = 12,
    WaitForLevelChunks = 13,
}

/// `clientbound/game_event`（0x25）：u8 事件 + f32 参数。
pub fn write_game_event(w: &mut Writer, event: GameEvent, param: f32) {
    w.varint(ID_PLAY_GAME_EVENT);
    w.u8(event as u8);
    w.f32(param);
}

/// `clientbound/set_chunk_cache_center`（0x5D）。
pub fn write_set_chunk_cache_center(w: &mut Writer, cx: i32, cz: i32) {
    w.varint(ID_PLAY_SET_CHUNK_CACHE_CENTER);
    w.varint(cx);
    w.varint(cz);
}

/// `clientbound/set_chunk_cache_radius`（0x5E）。
pub fn write_set_chunk_cache_radius(w: &mut Writer, radius: i32) {
    w.varint(ID_PLAY_SET_CHUNK_CACHE_RADIUS);
    w.varint(radius);
}

/// `clientbound/set_default_spawn_position`（0x60）：GlobalPos + yaw + pitch。
pub fn write_set_default_spawn_position(w: &mut Writer, dimension: &str, pos: BlockPos, yaw: f32, pitch: f32) {
    w.varint(ID_PLAY_SET_DEFAULT_SPAWN_POSITION);
    w.string(dimension);
    w.block_pos(pos);
    w.f32(yaw);
    w.f32(pitch);
}

/// `clientbound/player_abilities`（0x3F）。
pub fn write_player_abilities(
    w: &mut Writer,
    invulnerable: bool,
    is_flying: bool,
    can_fly: bool,
    instabuild: bool,
    flying_speed: f32,
    walking_speed: f32,
) {
    let mut flags = 0u8;
    if invulnerable {
        flags |= 0x01;
    }
    if is_flying {
        flags |= 0x02;
    }
    if can_fly {
        flags |= 0x04;
    }
    if instabuild {
        flags |= 0x08;
    }
    w.varint(ID_PLAY_PLAYER_ABILITIES);
    w.u8(flags);
    w.f32(flying_speed);
    w.f32(walking_speed);
}

/// `clientbound/keep_alive`（0x2B）。
pub fn write_keep_alive(w: &mut Writer, id: i64) {
    w.varint(ID_PLAY_KEEP_ALIVE);
    w.i64(id);
}

/// `clientbound/disconnect`（0x1F）。
pub fn write_disconnect(w: &mut Writer, json: &str) {
    w.varint(ID_PLAY_DISCONNECT);
    w.string(json);
}

/// `clientbound/system_chat`（0x78）：JSON 组件 + overlay 标记。
pub fn write_system_chat(w: &mut Writer, json: &str, overlay: bool) {
    w.varint(ID_PLAY_SYSTEM_CHAT);
    w.string(json);
    w.bool(overlay);
}

/// `clientbound/set_held_slot`（0x68）。
pub fn write_set_held_slot(w: &mut Writer, slot: i32) {
    w.varint(ID_PLAY_SET_HELD_SLOT);
    w.varint(slot);
}

/// `clientbound/set_time`（0x70）。
///
/// 26.2 改成了「世界时钟」模型：`long gameTime` + `Map<Holder<WorldClock>, ClockNetworkState>`。
/// 我们只发游戏时间、时钟更新留空（VarInt 0），客户端照常推进昼夜。
pub fn write_set_time(w: &mut Writer, game_time: i64) {
    w.varint(ID_PLAY_SET_TIME);
    w.i64(game_time);
    w.varint(0); // clockUpdates 空表
}

/// 光照数据（`ClientboundLightUpdatePacketData`）。
#[derive(Debug, Clone, Default)]
pub struct LightData {
    pub sky_mask: Vec<i64>,
    pub block_mask: Vec<i64>,
    pub empty_sky_mask: Vec<i64>,
    pub empty_block_mask: Vec<i64>,
    /// 每个元素是 2048 字节的 layer。
    pub sky_arrays: Vec<Vec<u8>>,
    pub block_arrays: Vec<Vec<u8>>,
}

/// `clientbound/level_chunk_with_light`（0x2C）。
///
/// `sections` 是已经按 1.21.5+ 格式拼好的 section 字节流：
/// `i16 非空气数 | 2B 保留 | 方块容器 | 生物群系容器` × 24。
/// `heightmaps` 是已编码好的 heightmap map（VarInt 数量 + …）。
pub fn write_level_chunk_with_light(
    w: &mut Writer,
    pos: ChunkPos,
    heightmaps: &[u8],
    sections: &[u8],
    light: &LightData,
) {
    w.varint(ID_PLAY_LEVEL_CHUNK_WITH_LIGHT);
    w.i32(pos.x);
    w.i32(pos.z);
    // ClientboundLevelChunkPacketData
    w.bytes(heightmaps);
    w.varint(sections.len() as i32);
    w.bytes(sections);
    w.varint(0); // 方块实体列表为空
    // ClientboundLightUpdatePacketData
    w.bitset(&light.sky_mask);
    w.bitset(&light.block_mask);
    w.bitset(&light.empty_sky_mask);
    w.bitset(&light.empty_block_mask);
    w.varint(light.sky_arrays.len() as i32);
    for a in &light.sky_arrays {
        w.varint(a.len() as i32);
        w.bytes(a);
    }
    w.varint(light.block_arrays.len() as i32);
    for a in &light.block_arrays {
        w.varint(a.len() as i32);
        w.bytes(a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::Reader;

    #[test]
    fn login_field_order_ends_with_online_mode_then_secure_chat() {
        let spawn = SpawnInfo::default();
        let mut w = Writer::new();
        write_login(
            &mut w,
            1,
            false,
            &["minecraft:overworld"],
            20,
            4,
            4,
            false,
            true,
            false,
            &spawn,
            true,
            false,
        );
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_LOGIN);
        // 尾部两个 bool：onlineMode=true, enforcesSecureChat=false
        assert_eq!(&bytes[bytes.len() - 2..], &[0x01, 0x00], "尾部必须是 onlineMode → enforcesSecureChat");
    }

    #[test]
    fn login_starts_with_fixed_int_player_id() {
        let spawn = SpawnInfo::default();
        let mut w = Writer::new();
        write_login(&mut w, 42, false, &[], 20, 4, 4, false, true, false, &spawn, false, false);
        let bytes = w.into_vec();
        // playerId 是 writeInt（4 字节定长），不是 VarInt
        assert_eq!(&bytes[1..5], &[0, 0, 0, 42]);
    }

    #[test]
    fn spawn_info_dimension_type_is_varint() {
        let mut spawn = SpawnInfo::default();
        spawn.dimension_type = 3;
        let mut w = Writer::new();
        write_login(&mut w, 1, false, &[], 20, 4, 4, false, true, false, &spawn, false, false);
        let bytes = w.into_vec();
        // spawn info 起点：1(id)+4(playerId)+1(hardcore)+1(levels=0)+6 个标量 = 13
        let mut r = Reader::new(&bytes[13..]);
        assert_eq!(r.varint().unwrap(), 3);
    }

    #[test]
    fn player_position_layout() {
        let mut w = Writer::new();
        write_player_position(&mut w, 7, (1.5, 64.0, -3.5), (0.0, 0.0, 0.0), 90.0, 0.0, 0);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_PLAYER_POSITION);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.varint().unwrap(), 7);
        assert_eq!(r.f64().unwrap(), 1.5);
        assert_eq!(r.f64().unwrap(), 64.0);
        assert_eq!(r.f64().unwrap(), -3.5);
        // delta(24) + yaw/xrot(8) + relatives(4)
        assert_eq!(r.remaining(), 24 + 8 + 4);
    }

    #[test]
    fn abilities_flags_pack_correctly() {
        let mut w = Writer::new();
        write_player_abilities(&mut w, true, false, true, true, 0.05, 0.1);
        let bytes = w.into_vec();
        assert_eq!(bytes[1], 0x01 | 0x04 | 0x08);
    }

    #[test]
    fn game_event_is_u8_plus_f32() {
        let mut w = Writer::new();
        write_game_event(&mut w, GameEvent::ChangeGameMode, 1.0);
        let bytes = w.into_vec();
        assert_eq!(bytes[1], 3);
        assert_eq!(&bytes[2..6], &1.0f32.to_be_bytes());
    }

    #[test]
    fn set_time_has_empty_clock_map() {
        let mut w = Writer::new();
        write_set_time(&mut w, 1000);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_SET_TIME);
        assert_eq!(bytes[9], 0x00, "clockUpdates 必须写空表（VarInt 0）");
    }

    #[test]
    fn chunk_packet_structure() {
        let light = LightData {
            sky_mask: vec![1, 2],
            block_mask: vec![],
            empty_sky_mask: vec![],
            empty_block_mask: vec![],
            sky_arrays: vec![vec![0u8; 2048]],
            block_arrays: vec![],
        };
        let mut w = Writer::new();
        write_level_chunk_with_light(&mut w, ChunkPos::new(3, -4), &[0x00], &[0xAA; 8], &light);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_LEVEL_CHUNK_WITH_LIGHT);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.i32().unwrap(), 3);
        assert_eq!(r.i32().unwrap(), -4);
        assert_eq!(r.varint().unwrap(), 0); // heightmaps 空
        assert_eq!(r.varint().unwrap(), 8); // sections 长度
        r.skip(8).unwrap();
        assert_eq!(r.varint().unwrap(), 0); // 方块实体数
        assert_eq!(r.bitset().unwrap(), vec![1, 2]);
        assert_eq!(r.bitset().unwrap(), Vec::<i64>::new());
    }

    #[test]
    fn system_chat_has_overlay_flag() {
        let mut w = Writer::new();
        write_system_chat(&mut w, r#"{"text":"hi"}"#, true);
        let bytes = w.into_vec();
        assert_eq!(*bytes.last().unwrap(), 1);
    }
}
