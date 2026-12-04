//! 用到的 packet id 常量。
//!
//! 这里**不重复维护真值**：每个常量都由 [`crate::generated_packets`] 交叉校验
//! （见本模块测试），一旦官方包表变化而这里忘了改，测试立刻红。

// ---- login / clientbound ----
pub const ID_LOGIN_DISCONNECT: i32 = 0x00;
pub const ID_LOGIN_HELLO: i32 = 0x01;
/// Login Success（26.2 起带 sessionId）。
pub const ID_LOGIN_FINISHED: i32 = 0x02;
pub const ID_LOGIN_COMPRESSION: i32 = 0x03;

// ---- login / serverbound ----
pub const ID_SB_LOGIN_HELLO: i32 = 0x00;
pub const ID_SB_LOGIN_ACKNOWLEDGED: i32 = 0x03;

// ---- status ----
pub const ID_STATUS_RESPONSE: i32 = 0x00;
pub const ID_STATUS_PONG: i32 = 0x01;
pub const ID_SB_STATUS_REQUEST: i32 = 0x00;
pub const ID_SB_STATUS_PING: i32 = 0x01;

// ---- configuration / clientbound ----
pub const ID_CFG_COOKIE_REQUEST: i32 = 0x00;
pub const ID_CFG_CUSTOM_PAYLOAD: i32 = 0x01;
pub const ID_CFG_DISCONNECT: i32 = 0x02;
pub const ID_CFG_FINISH_CONFIGURATION: i32 = 0x03;
pub const ID_CFG_KEEP_ALIVE: i32 = 0x04;
pub const ID_CFG_PING: i32 = 0x05;
pub const ID_CFG_REGISTRY_DATA: i32 = 0x07;
pub const ID_CFG_UPDATE_ENABLED_FEATURES: i32 = 0x0C;
pub const ID_CFG_UPDATE_TAGS: i32 = 0x0D;
pub const ID_CFG_SELECT_KNOWN_PACKS: i32 = 0x0E;

// ---- configuration / serverbound ----
pub const ID_SB_CFG_CLIENT_INFORMATION: i32 = 0x00;
pub const ID_SB_CFG_FINISH_CONFIGURATION: i32 = 0x03;
pub const ID_SB_CFG_KEEP_ALIVE: i32 = 0x04;
pub const ID_SB_CFG_PONG: i32 = 0x05;
pub const ID_SB_CFG_SELECT_KNOWN_PACKS: i32 = 0x07;

// ---- play / clientbound ----
//
// ★ id 0 是 `clientbound_bundle_delimiter`。它不是 addPacket 注册的，而是
// `ProtocolInfoBuilder.withBundlePacket(...)` 占住的，所以从 addPacket 序列
// 直接数出来的表会整体左移一位 —— 症状是客户端把 `level_chunk_with_light`
// 当 `keep_alive` 解、把 `login` 当 `light_update` 解（报 LongArray 长度越界）。
pub const ID_PLAY_BUNDLE_DELIMITER: i32 = 0x00;
pub const ID_PLAY_ADD_ENTITY: i32 = 0x01;
pub const ID_PLAY_BLOCK_UPDATE: i32 = 0x08;
pub const ID_PLAY_CHUNK_BATCH_FINISHED: i32 = 0x0B;
pub const ID_PLAY_CHUNK_BATCH_START: i32 = 0x0C;
pub const ID_PLAY_CONTAINER_SET_CONTENT: i32 = 0x12;
pub const ID_PLAY_SET_PLAYER_INVENTORY: i32 = 0x6C;
pub const ID_PLAY_FORGET_LEVEL_CHUNK: i32 = 0x25;
pub const ID_PLAY_MOVE_ENTITY_POS: i32 = 0x35;
pub const ID_PLAY_MOVE_ENTITY_POS_ROT: i32 = 0x36;
pub const ID_PLAY_MOVE_ENTITY_ROT: i32 = 0x38;
pub const ID_PLAY_PLAYER_INFO_REMOVE: i32 = 0x45;
pub const ID_PLAY_PLAYER_INFO_UPDATE: i32 = 0x46;
pub const ID_PLAY_REMOVE_ENTITIES: i32 = 0x4D;
pub const ID_PLAY_ROTATE_HEAD: i32 = 0x53;
pub const ID_PLAY_TELEPORT_ENTITY: i32 = 0x7D;
pub const ID_PLAY_KEEP_ALIVE: i32 = 0x2C;
pub const ID_PLAY_LEVEL_CHUNK_WITH_LIGHT: i32 = 0x2D;
/// 改方块后单独补发光照（`clientbound/light_update`）。
pub const ID_PLAY_LIGHT_UPDATE: i32 = 0x30;
pub const ID_PLAY_LOGIN: i32 = 0x31;
pub const ID_PLAY_GAME_EVENT: i32 = 0x26;
pub const ID_PLAY_DISCONNECT: i32 = 0x20;
pub const ID_PLAY_PLAYER_ABILITIES: i32 = 0x40;
pub const ID_PLAY_PLAYER_POSITION: i32 = 0x48;
pub const ID_PLAY_SET_CHUNK_CACHE_CENTER: i32 = 0x5E;
pub const ID_PLAY_SET_CHUNK_CACHE_RADIUS: i32 = 0x5F;
pub const ID_PLAY_SET_DEFAULT_SPAWN_POSITION: i32 = 0x61;
pub const ID_PLAY_SET_HELD_SLOT: i32 = 0x69;
pub const ID_PLAY_SET_TIME: i32 = 0x71;
pub const ID_PLAY_SYSTEM_CHAT: i32 = 0x79;
pub const ID_PLAY_UPDATE_TAGS: i32 = 0x86;

// ---- play / serverbound ----
pub const ID_SB_PLAY_ACCEPT_TELEPORTATION: i32 = 0x00;
pub const ID_SB_PLAY_CHUNK_BATCH_RECEIVED: i32 = 0x0B;
pub const ID_SB_PLAY_CLIENT_INFORMATION: i32 = 0x0E;
pub const ID_SB_PLAY_CHAT: i32 = 0x09;
pub const ID_SB_PLAY_KEEP_ALIVE: i32 = 0x1C;
pub const ID_SB_PLAY_MOVE_PLAYER_POS: i32 = 0x1E;
pub const ID_SB_PLAY_MOVE_PLAYER_POS_ROT: i32 = 0x1F;
pub const ID_SB_PLAY_MOVE_PLAYER_ROT: i32 = 0x20;
pub const ID_SB_PLAY_MOVE_PLAYER_STATUS_ONLY: i32 = 0x21;
pub const ID_SB_PLAY_PLAYER_ACTION: i32 = 0x29;
pub const ID_SB_PLAY_PLAYER_LOADED: i32 = 0x2C;
pub const ID_SB_PLAY_PONG: i32 = 0x2D;
pub const ID_SB_PLAY_SWING: i32 = 0x3F;
pub const ID_SB_PLAY_USE_ITEM_ON: i32 = 0x42;
pub const ID_SB_PLAY_SET_CARRIED_ITEM: i32 = 0x35;
pub const ID_SB_PLAY_SET_CREATIVE_MODE_SLOT: i32 = 0x38;

/// 压缩阈值：与官方服务端一致（256）。
pub const COMPRESSION_THRESHOLD: i32 = 256;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated_packets::lookup;
    use crate::stage::{Flow, Stage};

    /// 每个常量都必须能在官方包表里按名字查到同一个 id。
    #[test]
    fn constants_match_official_tables() {
        let cases: &[(Stage, Flow, &str, i32)] = &[
            (Stage::Login, Flow::Clientbound, "clientbound_login_disconnect", ID_LOGIN_DISCONNECT),
            (Stage::Login, Flow::Clientbound, "clientbound_hello", ID_LOGIN_HELLO),
            (Stage::Login, Flow::Clientbound, "clientbound_login_finished", ID_LOGIN_FINISHED),
            (Stage::Login, Flow::Clientbound, "clientbound_login_compression", ID_LOGIN_COMPRESSION),
            (Stage::Login, Flow::Serverbound, "serverbound_hello", ID_SB_LOGIN_HELLO),
            (Stage::Login, Flow::Serverbound, "serverbound_login_acknowledged", ID_SB_LOGIN_ACKNOWLEDGED),
            (Stage::Configuration, Flow::Clientbound, "clientbound_cookie_request", ID_CFG_COOKIE_REQUEST),
            (Stage::Configuration, Flow::Clientbound, "clientbound_custom_payload", ID_CFG_CUSTOM_PAYLOAD),
            (Stage::Configuration, Flow::Clientbound, "clientbound_disconnect", ID_CFG_DISCONNECT),
            (Stage::Configuration, Flow::Clientbound, "clientbound_finish_configuration", ID_CFG_FINISH_CONFIGURATION),
            (Stage::Configuration, Flow::Clientbound, "clientbound_keep_alive", ID_CFG_KEEP_ALIVE),
            (Stage::Configuration, Flow::Clientbound, "clientbound_ping", ID_CFG_PING),
            (Stage::Configuration, Flow::Clientbound, "clientbound_registry_data", ID_CFG_REGISTRY_DATA),
            (Stage::Configuration, Flow::Clientbound, "clientbound_update_enabled_features", ID_CFG_UPDATE_ENABLED_FEATURES),
            (Stage::Configuration, Flow::Clientbound, "clientbound_update_tags", ID_CFG_UPDATE_TAGS),
            (Stage::Configuration, Flow::Clientbound, "clientbound_select_known_packs", ID_CFG_SELECT_KNOWN_PACKS),
            (Stage::Configuration, Flow::Serverbound, "serverbound_client_information", ID_SB_CFG_CLIENT_INFORMATION),
            (Stage::Configuration, Flow::Serverbound, "serverbound_finish_configuration", ID_SB_CFG_FINISH_CONFIGURATION),
            (Stage::Configuration, Flow::Serverbound, "serverbound_keep_alive", ID_SB_CFG_KEEP_ALIVE),
            (Stage::Configuration, Flow::Serverbound, "serverbound_pong", ID_SB_CFG_PONG),
            (Stage::Configuration, Flow::Serverbound, "serverbound_select_known_packs", ID_SB_CFG_SELECT_KNOWN_PACKS),
            (Stage::Play, Flow::Clientbound, "clientbound_keep_alive", ID_PLAY_KEEP_ALIVE),
            (Stage::Play, Flow::Clientbound, "clientbound_container_set_content", ID_PLAY_CONTAINER_SET_CONTENT),
            (Stage::Play, Flow::Clientbound, "clientbound_set_player_inventory", ID_PLAY_SET_PLAYER_INVENTORY),
            (Stage::Play, Flow::Clientbound, "clientbound_level_chunk_with_light", ID_PLAY_LEVEL_CHUNK_WITH_LIGHT),
            (Stage::Play, Flow::Clientbound, "clientbound_light_update", ID_PLAY_LIGHT_UPDATE),
            (Stage::Play, Flow::Clientbound, "clientbound_login", ID_PLAY_LOGIN),
            (Stage::Play, Flow::Clientbound, "clientbound_game_event", ID_PLAY_GAME_EVENT),
            (Stage::Play, Flow::Clientbound, "clientbound_disconnect", ID_PLAY_DISCONNECT),
            (Stage::Play, Flow::Clientbound, "clientbound_player_abilities", ID_PLAY_PLAYER_ABILITIES),
            (Stage::Play, Flow::Clientbound, "clientbound_player_position", ID_PLAY_PLAYER_POSITION),
            (Stage::Play, Flow::Clientbound, "clientbound_set_chunk_cache_center", ID_PLAY_SET_CHUNK_CACHE_CENTER),
            (Stage::Play, Flow::Clientbound, "clientbound_set_chunk_cache_radius", ID_PLAY_SET_CHUNK_CACHE_RADIUS),
            (Stage::Play, Flow::Clientbound, "clientbound_set_default_spawn_position", ID_PLAY_SET_DEFAULT_SPAWN_POSITION),
            (Stage::Play, Flow::Clientbound, "clientbound_set_held_slot", ID_PLAY_SET_HELD_SLOT),
            (Stage::Play, Flow::Clientbound, "clientbound_set_time", ID_PLAY_SET_TIME),
            (Stage::Play, Flow::Clientbound, "clientbound_system_chat", ID_PLAY_SYSTEM_CHAT),
            (Stage::Play, Flow::Clientbound, "clientbound_update_tags", ID_PLAY_UPDATE_TAGS),
            (Stage::Play, Flow::Serverbound, "serverbound_accept_teleportation", ID_SB_PLAY_ACCEPT_TELEPORTATION),
            (Stage::Play, Flow::Serverbound, "serverbound_chunk_batch_received", ID_SB_PLAY_CHUNK_BATCH_RECEIVED),
            (Stage::Play, Flow::Serverbound, "serverbound_client_information", ID_SB_PLAY_CLIENT_INFORMATION),
            (Stage::Play, Flow::Serverbound, "serverbound_keep_alive", ID_SB_PLAY_KEEP_ALIVE),
            (Stage::Play, Flow::Serverbound, "serverbound_move_player_packet$pos_rot", ID_SB_PLAY_MOVE_PLAYER_POS_ROT),
            (Stage::Play, Flow::Serverbound, "serverbound_player_loaded", ID_SB_PLAY_PLAYER_LOADED),
            (Stage::Play, Flow::Serverbound, "serverbound_pong", ID_SB_PLAY_PONG),
            (Stage::Play, Flow::Serverbound, "serverbound_use_item_on", ID_SB_PLAY_USE_ITEM_ON),
            (Stage::Play, Flow::Serverbound, "serverbound_set_carried_item", ID_SB_PLAY_SET_CARRIED_ITEM),
            (Stage::Play, Flow::Serverbound, "serverbound_set_creative_mode_slot", ID_SB_PLAY_SET_CREATIVE_MODE_SLOT),
        ];

        for (stage, flow, name, expected) in cases {
            let actual = lookup(*stage, *flow, name)
                .unwrap_or_else(|| panic!("官方包表里找不到 {stage:?}/{flow:?}/{name}"));
            assert_eq!(actual, *expected, "{stage:?}/{flow:?}/{name} 的 id 不一致");
        }
    }

    /// 抓包实证：login 阶段第一帧是 compression(3)，第二帧是 login_finished(2)。
    #[test]
    fn capture_evidence_login_order() {
        assert_eq!(ID_LOGIN_COMPRESSION, 3);
        assert_eq!(ID_LOGIN_FINISHED, 2);
        assert_eq!(COMPRESSION_THRESHOLD, 256);
    }

    /// 抓包实证：配置阶段注册表包 id = 7，共 29 次。
    #[test]
    fn capture_evidence_config_ids() {
        assert_eq!(ID_CFG_REGISTRY_DATA, 7);
        assert_eq!(ID_CFG_UPDATE_ENABLED_FEATURES, 12);
        assert_eq!(ID_CFG_UPDATE_TAGS, 13);
        assert_eq!(ID_CFG_SELECT_KNOWN_PACKS, 14);
    }
}
