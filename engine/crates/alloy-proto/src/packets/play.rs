//! Play 阶段。
//!
//! ★ 注意 `ClientboundLoginPacket` 尾部字段序（26.2 实测）：
//! `… commonPlayerSpawnInfo` → `onlineMode` → `enforcesSecureChat`。
//! 之前写反了；两者都 false 时字节相同，所以这个错位一直没暴露。

use alloy_core::{BlockPos, ChunkPos, Direction, Uuid};

use crate::ids::{
    ID_PLAY_ADD_ENTITY, ID_PLAY_BLOCK_UPDATE, ID_PLAY_CHUNK_BATCH_FINISHED,
    ID_PLAY_CHUNK_BATCH_START, ID_PLAY_DISCONNECT,
    ID_PLAY_FORGET_LEVEL_CHUNK, ID_PLAY_GAME_EVENT, ID_PLAY_KEEP_ALIVE,
    ID_PLAY_LEVEL_CHUNK_WITH_LIGHT, ID_PLAY_LIGHT_UPDATE, ID_PLAY_LOGIN, ID_PLAY_MOVE_ENTITY_POS,
    ID_PLAY_MOVE_ENTITY_POS_ROT, ID_PLAY_MOVE_ENTITY_ROT, ID_PLAY_PLAYER_ABILITIES,
    ID_PLAY_PLAYER_INFO_REMOVE, ID_PLAY_PLAYER_INFO_UPDATE, ID_PLAY_PLAYER_POSITION,
    ID_PLAY_REMOVE_ENTITIES, ID_PLAY_ROTATE_HEAD, ID_PLAY_SET_CHUNK_CACHE_CENTER,
    ID_PLAY_SET_CHUNK_CACHE_RADIUS, ID_PLAY_SET_DEFAULT_SPAWN_POSITION, ID_PLAY_SET_HELD_SLOT,
    ID_PLAY_SET_PLAYER_INVENTORY, ID_PLAY_SET_TIME, ID_PLAY_SYSTEM_CHAT, ID_PLAY_TELEPORT_ENTITY,
};
use crate::nbt::{self, Tag};
use crate::writer::Writer;

/// 把角度（度）压成 1 字节，与 `Mth.packDegrees` 一致：`(byte)(deg * 256 / 360)`。
///
/// ★ 必须先在 `i32` 里截断再窄化成 `u8`（Java 是 `(byte)` 窄化 = 回绕）。
/// 直接 `as i8` 是**饱和**转换：180° 会被压成 127 而不是 0x80。
pub fn pack_degrees(deg: f32) -> u8 {
    ((deg * 256.0 / 360.0) as i32) as u8
}

/// 位置增量压成 i16，与 `(short)(d * 4096.0)` 一致（同样是回绕不是饱和）。
pub fn pack_relative(delta: f64) -> i16 {
    ((delta * 4096.0) as i32) as i16
}

/// `EntityType` 在 `minecraft:entity_type` 注册表里的下标。
///
/// ★ 这个注册表**不在配置阶段下发**（官方只发 29 个，其中没有 entity_type），
/// 客户端用的是内置表，所以下标必须与官方 `BuiltInRegistries.ENTITY_TYPE` 一致。
/// 数值由 `tools/mcdata/DumpEntityTypes.java` 从官方 26.2 服务端导出。
pub mod entity_type {
    /// `minecraft:player`
    pub const PLAYER: i32 = 156;
}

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

/// `clientbound/login`（0x31）：进入世界的第一个包。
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

/// `clientbound/disconnect`（0x20）。
///
/// 断开原因也是 **NBT 组件**，不是 JSON 字符串。
pub fn write_disconnect(w: &mut Writer, reason: &Tag) {
    w.varint(ID_PLAY_DISCONNECT);
    nbt::write_network_nbt(w, reason);
}

/// `clientbound/system_chat`（0x79）：NBT 组件 + overlay 标记。
///
/// 26.2 的 `Component` 走 `ComponentSerialization.STREAM_CODEC`，
/// 线上是 `FriendlyByteBuf.writeNbt` 的格式。写成 JSON 字符串客户端会报
/// `Invalid tag id: 72`（`{` 后面的长度字节被当成 tag id）。
pub fn write_system_chat(w: &mut Writer, component: &Tag, overlay: bool) {
    w.varint(ID_PLAY_SYSTEM_CHAT);
    nbt::write_network_nbt(w, component);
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

/// `clientbound/forget_level_chunk`（0x24）：让客户端丢掉一个区块。
///
/// 线格式是一个 long：`(x & 0xFFFFFFFF) | ((z & 0xFFFFFFFF) << 32)`
/// （官方 `ChunkPos.pack(int,int)`）。
pub fn write_forget_level_chunk(w: &mut Writer, pos: ChunkPos) {
    w.varint(ID_PLAY_FORGET_LEVEL_CHUNK);
    w.i64(pos.to_long());
}

/// `clientbound/chunk_batch_start`（0x0B）：一个区块批次的开始，无字段。
///
/// ★ 原版 `PlayerChunkSender.sendNextChunks` 是「start → 若干 chunk → finished(数量)」
/// 三段式。客户端靠 finished 里的数量回算「每 tick 想要多少个区块」，
/// 缺了这两个包，客户端不会认为区块下发结束。
pub fn write_chunk_batch_start(w: &mut Writer) {
    w.varint(ID_PLAY_CHUNK_BATCH_START);
}

/// `clientbound/chunk_batch_finished`（0x0A）：批次结束，带本批区块数。
pub fn write_chunk_batch_finished(w: &mut Writer, batch_size: i32) {
    w.varint(ID_PLAY_CHUNK_BATCH_FINISHED);
    w.varint(batch_size);
}

// ==================== 多玩家同步 ====================

/// `ClientboundPlayerInfoUpdatePacket.Action` 的位掩码（EnumSet 按 ordinal 排位）。
///
/// 线格式：`writeEnumSet` 写**定长**位域，8 个枚举值 → 1 字节。
pub mod info_action {
    pub const ADD_PLAYER: u8 = 1 << 0;
    pub const INITIALIZE_CHAT: u8 = 1 << 1;
    pub const UPDATE_GAME_MODE: u8 = 1 << 2;
    pub const UPDATE_LISTED: u8 = 1 << 3;
    pub const UPDATE_LATENCY: u8 = 1 << 4;
    pub const UPDATE_DISPLAY_NAME: u8 = 1 << 5;
    pub const UPDATE_LIST_ORDER: u8 = 1 << 6;
    pub const UPDATE_HAT: u8 = 1 << 7;

    /// 进服时最常用的一组：进 tab 列表所需的最小集合（不含聊天会话与显示名）。
    pub const INITIAL: u8 = ADD_PLAYER | UPDATE_GAME_MODE | UPDATE_LISTED | UPDATE_LATENCY;
}

/// tab 列表里的一条玩家信息。
#[derive(Debug, Clone)]
pub struct PlayerInfoEntry {
    pub uuid: Uuid,
    pub name: String,
    /// 0=生存 1=创造 2=冒险 3=旁观。
    pub game_mode: u8,
    pub listed: bool,
    pub latency: i32,
    /// 列表排序权重，0 表示默认。
    pub list_order: i32,
}

/// `clientbound/player_info_update`（0x45）。
///
/// 每个条目 = UUID + 按 [`info_action`] 位从低到高依次写各字段。
pub fn write_player_info_update(w: &mut Writer, actions: u8, entries: &[PlayerInfoEntry]) {
    w.varint(ID_PLAY_PLAYER_INFO_UPDATE);
    w.u8(actions); // EnumSet 定长位域：8 个值 → 1 字节
    w.varint(entries.len() as i32);
    for e in entries {
        w.uuid(&e.uuid);
        if actions & info_action::ADD_PLAYER != 0 {
            w.string(&e.name); // PLAYER_NAME（上限 16 字符）
            w.varint(0); // GAME_PROFILE_PROPERTIES 空表
        }
        if actions & info_action::INITIALIZE_CHAT != 0 {
            w.bool(false); // 无聊天会话（离线模式没有签名密钥）
        }
        if actions & info_action::UPDATE_GAME_MODE != 0 {
            w.varint(e.game_mode as i32);
        }
        if actions & info_action::UPDATE_LISTED != 0 {
            w.bool(e.listed);
        }
        if actions & info_action::UPDATE_LATENCY != 0 {
            w.varint(e.latency);
        }
        if actions & info_action::UPDATE_DISPLAY_NAME != 0 {
            w.bool(false); // Optional<Component> 为空 → 客户端用 profile 名字
        }
        if actions & info_action::UPDATE_LIST_ORDER != 0 {
            w.varint(e.list_order);
        }
        if actions & info_action::UPDATE_HAT != 0 {
            w.bool(true);
        }
    }
}

/// `clientbound/player_info_remove`（0x44）：把玩家从 tab 列表移除。
pub fn write_player_info_remove(w: &mut Writer, uuids: &[Uuid]) {
    w.varint(ID_PLAY_PLAYER_INFO_REMOVE);
    w.varint(uuids.len() as i32);
    for u in uuids {
        w.uuid(u);
    }
}

/// `clientbound/add_entity`（0x00）：在客户端世界里生成一个实体。
///
/// 速度用 `LpVec3` 编码；全 0 时它只写 1 个字节 `0x00`（见官方 `LpVec3.write`：
/// `absMax < 3.05e-5` 直接写 0 返回），所以这里固定写 0 即可。
#[allow(clippy::too_many_arguments)]
pub fn write_add_entity(
    w: &mut Writer,
    entity_id: i32,
    uuid: &Uuid,
    entity_type: i32,
    pos: (f64, f64, f64),
    yaw: f32,
    pitch: f32,
    head_yaw: f32,
) {
    w.varint(ID_PLAY_ADD_ENTITY);
    w.varint(entity_id);
    w.uuid(uuid);
    w.varint(entity_type);
    w.f64(pos.0);
    w.f64(pos.1);
    w.f64(pos.2);
    w.u8(0); // LpVec3 零速度
    w.u8(pack_degrees(pitch));
    w.u8(pack_degrees(yaw));
    w.u8(pack_degrees(head_yaw));
    w.varint(0); // data（玩家用不到，0 = 无额外数据）
}

/// `clientbound/remove_entities`（0x4C）：移除实体。
pub fn write_remove_entities(w: &mut Writer, ids: &[i32]) {
    w.varint(ID_PLAY_REMOVE_ENTITIES);
    w.varint(ids.len() as i32);
    for id in ids {
        w.varint(*id);
    }
}

/// `clientbound/teleport_entity`（0x7C）：实体绝对传送。
pub fn write_teleport_entity(
    w: &mut Writer,
    entity_id: i32,
    pos: (f64, f64, f64),
    delta: (f64, f64, f64),
    yaw: f32,
    pitch: f32,
    on_ground: bool,
) {
    w.varint(ID_PLAY_TELEPORT_ENTITY);
    w.varint(entity_id);
    w.f64(pos.0);
    w.f64(pos.1);
    w.f64(pos.2);
    w.f64(delta.0);
    w.f64(delta.1);
    w.f64(delta.2);
    w.f32(yaw);
    w.f32(pitch);
    w.i32(0); // relatives 空集
    w.bool(on_ground);
}

/// `clientbound/move_entity_packet$pos_rot`（0x35）：小位移 + 转向。
///
/// 位移是 1/4096 方块为单位的 i16，所以只能表达 ±8 格以内的变化；
/// 超出就必须退回 [`write_teleport_entity`]。
pub fn write_move_entity_pos_rot(
    w: &mut Writer,
    entity_id: i32,
    delta: (f64, f64, f64),
    yaw: f32,
    pitch: f32,
    on_ground: bool,
) {
    w.varint(ID_PLAY_MOVE_ENTITY_POS_ROT);
    w.varint(entity_id);
    w.i16(pack_relative(delta.0));
    w.i16(pack_relative(delta.1));
    w.i16(pack_relative(delta.2));
    w.u8(pack_degrees(yaw));
    w.u8(pack_degrees(pitch));
    w.bool(on_ground);
}

/// `clientbound/move_entity_packet$pos`（0x34）：只动位置不转向。
pub fn write_move_entity_pos(
    w: &mut Writer,
    entity_id: i32,
    delta: (f64, f64, f64),
    on_ground: bool,
) {
    w.varint(ID_PLAY_MOVE_ENTITY_POS);
    w.varint(entity_id);
    w.i16(pack_relative(delta.0));
    w.i16(pack_relative(delta.1));
    w.i16(pack_relative(delta.2));
    w.bool(on_ground);
}

/// `clientbound/move_entity_packet$rot`（0x37）：原地转头。
pub fn write_move_entity_rot(w: &mut Writer, entity_id: i32, yaw: f32, pitch: f32, on_ground: bool) {
    w.varint(ID_PLAY_MOVE_ENTITY_ROT);
    w.varint(entity_id);
    w.u8(pack_degrees(yaw));
    w.u8(pack_degrees(pitch));
    w.bool(on_ground);
}

/// `clientbound/rotate_head`（0x52）：头部独立转动（身体不动时用）。
pub fn write_rotate_head(w: &mut Writer, entity_id: i32, head_yaw: f32) {
    w.varint(ID_PLAY_ROTATE_HEAD);
    w.varint(entity_id);
    w.u8(pack_degrees(head_yaw));
}

/// 构造一条 `serverbound/chat`（测试客户端用）。
///
/// 离线模式没有签名密钥，所以签名位写 false、`lastSeenMessages` 写空：
/// `offset=0` + 定长 20 位位集（4 字节）+ checksum(1 字节)。
pub fn write_sb_chat(w: &mut Writer, message: &str, timestamp_ms: i64) {
    w.varint(crate::ids::ID_SB_PLAY_CHAT);
    w.string(message);
    w.i64(timestamp_ms); // Instant
    w.i64(0); // salt
    w.bool(false); // 无 MessageSignature
    w.varint(0); // lastSeenMessages.offset
    w.i32(0); // 定长 20 位位集 → 1 个 int
    w.u8(0); // checksum
}

/// 从 `serverbound/chat` 里取出消息正文。
///
/// 26.2 的字段序：`message(string 256)` → `timestamp(long)` → `salt(long)`
/// → `signature(Optional)` → `lastSeenMessages(Update)`。
/// 我们只要正文，后面全是签名相关的东西（离线模式没有密钥，直接忽略）。
pub fn read_chat_message(body: &[u8]) -> Option<String> {
    let mut r = crate::reader::Reader::new(body);
    let _id = r.varint().ok()?;
    r.string(256).ok()
}

/// 拼一条 `<名字> 内容` 的聊天组件。
///
/// 组件走 NBT（见 [`crate::nbt`]），字符串是「u16 长度 + 字节」，
/// 名字和聊天内容里带引号、换行、`\u0000` 都只是普通字节，
/// 不存在「转义漏了就能伪造组件字段」的问题。
pub fn chat_component(name: &str, message: &str) -> Tag {
    nbt::text_component(&format!("<{name}> {message}"), None)
}

/// `clientbound/block_update`（0x07）：单个方块变化。
///
/// `state` 是全局方块状态 id（官方 `Block.BLOCK_STATE_REGISTRY` 的下标，
/// 与区块调色板里用的是同一套 id）。
pub fn write_block_update(w: &mut Writer, pos: BlockPos, state: u32) {
    w.varint(ID_PLAY_BLOCK_UPDATE);
    w.block_pos(pos);
    w.varint(state as i32);
}

/// 构造一条 `serverbound/player_action`（测试客户端用）。
pub fn write_sb_player_action(w: &mut Writer, action: i32, pos: BlockPos) {
    w.varint(crate::ids::ID_SB_PLAY_PLAYER_ACTION);
    w.varint(action);
    w.block_pos(pos);
    w.u8(0); // direction = DOWN
    w.varint(0); // sequence
}

/// 从 `serverbound/player_action` 里取出 `(action, pos)`。
///
/// 26.2 的字段序：`action(varint enum)` → `pos(BlockPos)` → `direction(byte)` → `sequence(varint)`。
/// `action == 0` 是 `START_DESTROY_BLOCK`（创造模式点一下就是它）。
pub fn read_player_action(body: &[u8]) -> Option<(i32, BlockPos)> {
    let mut r = crate::reader::Reader::new(body);
    let _id = r.varint().ok()?;
    let action = r.varint().ok()?;
    let pos = r.block_pos().ok()?;
    Some((action, pos))
}

/// `player_action` 里表示「开始破坏方块」的动作号。
pub const ACTION_START_DESTROY_BLOCK: i32 = 0;

// ---------------------------------------------------------------------------
// 物品
// ---------------------------------------------------------------------------

/// 一个物品堆。`count == 0` 表示空格子。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ItemStack {
    /// `minecraft:item` 注册表下标。
    pub item: i32,
    pub count: i32,
}

impl ItemStack {
    pub const EMPTY: ItemStack = ItemStack { item: 0, count: 0 };

    pub const fn new(item: i32, count: i32) -> Self {
        ItemStack { item, count }
    }

    pub const fn is_empty(self) -> bool {
        self.count <= 0
    }
}

/// 写一个 `ItemStack`，用的是官方的 `OPTIONAL_STREAM_CODEC`。
///
/// 线上格式（`ItemStack.createOptionalStreamCodec` 反汇编得到）：
/// ```text
/// count: VarInt            // 0 = 空，到此为止
/// item:  VarInt            // Item.STREAM_CODEC → 注册表下标
/// patch: VarInt VarInt     // DataComponentPatch：added 数量 / removed 数量
/// ```
/// 我们发的都是「没有任何数据组件」的裸物品，所以 patch 是两个 0。
pub fn write_item_stack(w: &mut Writer, stack: ItemStack) {
    if stack.is_empty() {
        w.varint(0);
        return;
    }
    w.varint(stack.count);
    w.varint(stack.item);
    w.varint(0); // added components
    w.varint(0); // removed components
}

/// `clientbound/set_player_inventory`（0x6B）：设置背包里单个槽位。
///
/// 槽位号就是 `Inventory` 的下标：`0..=8` 快捷栏、`9..=35` 主背包、
/// `36..=39` 盔甲、`40` 副手。
///
/// 选它而不是 `container_set_content` 是因为后者要按 `InventoryMenu` 的
/// 46 格布局整份重发，一旦布局记错客户端背包就全乱；单槽发包没有任何布局假设。
pub fn write_set_player_inventory(w: &mut Writer, slot: i32, stack: ItemStack) {
    w.varint(ID_PLAY_SET_PLAYER_INVENTORY);
    w.varint(slot);
    write_item_stack(w, stack);
}

// ---------------------------------------------------------------------------
// use_item_on（放置方块）
// ---------------------------------------------------------------------------

/// `serverbound/use_item_on` 的解析结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseItemOn {
    /// 0 = 主手，1 = 副手（`InteractionHand` 枚举）。
    pub hand: i32,
    /// 被点击的方块。
    pub pos: BlockPos,
    /// 点击的是哪个面（`Direction` 枚举，Down=0 … East=5）。
    pub face: Direction,
    /// 客户端自增的交互序号，原版会拿来回 `ack_block_change`；我们忽略。
    pub sequence: i32,
}

/// 从 `serverbound/use_item_on` 里取出点击信息。
///
/// 26.2 字段序：`hand(VarInt enum)` → `blockHit(BlockHitResult)` → `sequence(VarInt)`，
/// 其中 `BlockHitResult` 是
/// `pos(BlockPos i64)` → `direction(VarInt enum)` → `x/y/z(3×f32)` → `inside(bool)` → `worldBorder(bool)`。
pub fn read_use_item_on(body: &[u8]) -> Option<UseItemOn> {
    let mut r = crate::reader::Reader::new(body);
    let _id = r.varint().ok()?;
    let hand = r.varint().ok()?;
    let pos = r.block_pos().ok()?;
    let face = match r.varint().ok()? {
        0 => Direction::Down,
        1 => Direction::Up,
        2 => Direction::North,
        3 => Direction::South,
        4 => Direction::West,
        5 => Direction::East,
        _ => return None,
    };
    // 三个浮点偏移 + 两个 bool 我们不关心，但要跳过才能读到 sequence
    let _hit_x = r.f32().ok()?;
    let _hit_y = r.f32().ok()?;
    let _hit_z = r.f32().ok()?;
    let _inside = r.u8().ok()?;
    let _world_border = r.u8().ok()?;
    let sequence = r.varint().ok()?;
    Some(UseItemOn { hand, pos, face, sequence })
}

/// 构造一条 `serverbound/use_item_on`（测试客户端用）。
///
/// 点击偏移取方块中心（0.5, 0.5, 0.5），`inside = true`。
pub fn write_sb_use_item_on(w: &mut Writer, pos: BlockPos, face: Direction, sequence: i32) {
    w.varint(crate::ids::ID_SB_PLAY_USE_ITEM_ON);
    w.varint(0); // hand = MAIN_HAND
    w.block_pos(pos);
    w.varint(face as i32);
    w.f32(0.5);
    w.f32(0.5);
    w.f32(0.5);
    w.u8(1); // inside
    w.u8(0); // world_border_hit
    w.varint(sequence);
}

// ---------------------------------------------------------------------------
// 快捷栏切换 / 创造模式改物品
// ---------------------------------------------------------------------------

/// 读 `serverbound/set_carried_item`（0x35）：只有一个 `short` 槽位号。
pub fn read_set_carried_item(body: &[u8]) -> Option<i32> {
    let mut r = crate::reader::Reader::new(body);
    let _id = r.varint().ok()?;
    let slot = r.i16().ok()?;
    Some(slot as i32)
}

/// 读 `serverbound/set_creative_mode_slot`（0x38）：`short slot` + `ItemStack`。
///
/// 槽位用的是 `InventoryMenu` 的下标：`36..=44` 是快捷栏 0..8，`45` 是副手。
/// 返回 `(slot, stack)`，`stack` 为空表示这一格被清空。
pub fn read_set_creative_mode_slot(body: &[u8]) -> Option<(i32, ItemStack)> {
    let mut r = crate::reader::Reader::new(body);
    let _id = r.varint().ok()?;
    let slot = r.i16().ok()? as i32;
    let stack = read_item_stack(&mut r)?;
    Some((slot, stack))
}

/// 读一个 `ItemStack`（`OPTIONAL_STREAM_CODEC`），与 [`write_item_stack`] 对称。
pub fn read_item_stack(r: &mut crate::reader::Reader<'_>) -> Option<ItemStack> {
    let count = r.varint().ok()?;
    if count <= 0 {
        return Some(ItemStack::EMPTY);
    }
    let item = r.varint().ok()?;
    // DataComponentPatch：added / removed 两个数量。我们只认「都是 0」的裸物品，
    // 带组件的一律当空 —— 与其猜组件内容，不如明确不支持。
    let added = r.varint().ok()?;
    let removed = r.varint().ok()?;
    if added != 0 || removed != 0 {
        return None;
    }
    Some(ItemStack { item, count })
}

/// 光照数据（`ClientboundLightUpdatePacketData`）。#[derive(Debug, Clone, Default)]
pub struct LightData {
    pub sky_mask: Vec<i64>,
    pub block_mask: Vec<i64>,
    pub empty_sky_mask: Vec<i64>,
    pub empty_block_mask: Vec<i64>,
    /// 每个元素是 2048 字节的 layer。
    pub sky_arrays: Vec<Vec<u8>>,
    pub block_arrays: Vec<Vec<u8>>,
}

/// `ClientboundLightUpdatePacketData` 的线上布局。
///
/// 这个结构被两个包共用：`level_chunk_with_light`（整块带光下发）和
/// `light_update`（只补发光照）。反汇编确认两处 `write` 逐字节相同：
/// 4 个 bitset + 两个 collection（每个元素又是 VarInt 长度 + 数据）。
fn write_light_body(w: &mut Writer, light: &LightData) {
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

/// `clientbound/level_chunk_with_light`（0x2D）。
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
    write_light_body(w, light);
}

/// `clientbound/light_update`（0x30）：只补发一个区块的光照。
///
/// 反汇编确认字段序是 `VarInt x | VarInt z | LightUpdatePacketData`，
/// 注意区块坐标是 **VarInt**（不是整块包里的 i32），后面那段与整块包完全一致。
///
/// 用途：玩家挖/放方块之后，受影响的区块（含跨区块的邻居）要单独补一发光照，
/// 否则已经进了世界的客户端看到的是改之前的光。
pub fn write_light_update(w: &mut Writer, pos: ChunkPos, light: &LightData) {
    w.varint(ID_PLAY_LIGHT_UPDATE);
    w.varint(pos.x);
    w.varint(pos.z);
    write_light_body(w, light);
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
    fn light_update_starts_with_varint_chunk_coords() {
        let light = LightData {
            sky_mask: vec![0b11],
            block_mask: vec![],
            empty_sky_mask: vec![],
            empty_block_mask: vec![0b11],
            sky_arrays: vec![vec![7u8; 2048], vec![9u8; 2048]],
            block_arrays: vec![],
        };
        let mut w = Writer::new();
        write_light_update(&mut w, ChunkPos::new(300, -1), &light);
        let bytes = w.into_vec();

        assert_eq!(bytes[0] as i32, ID_PLAY_LIGHT_UPDATE);
        let mut r = Reader::new(&bytes[1..]);
        // ★ 坐标是 VarInt（整块包是 i32），300 要占两个字节
        assert_eq!(r.varint().unwrap(), 300);
        assert_eq!(r.varint().unwrap(), -1);
        assert_eq!(r.bitset().unwrap(), vec![0b11]);
        assert_eq!(r.bitset().unwrap(), Vec::<i64>::new());
        assert_eq!(r.bitset().unwrap(), Vec::<i64>::new());
        assert_eq!(r.bitset().unwrap(), vec![0b11]);
        assert_eq!(r.varint().unwrap(), 2, "两个天空光数组");
        assert_eq!(r.varint().unwrap(), 2048);
        assert_eq!(r.u8().unwrap(), 7);
        r.skip(2047).unwrap();
        assert_eq!(r.varint().unwrap(), 2048, "第二个数组也带自己的长度");
        assert_eq!(r.u8().unwrap(), 9);
        r.skip(2047).unwrap();
        assert_eq!(r.varint().unwrap(), 0, "没有方块光数组");
    }

    #[test]
    fn light_body_is_shared_with_the_chunk_packet() {
        // 两个包的「光照部分」必须逐字节一致 —— 抽出来共用的意义就在这里
        let light = LightData {
            sky_mask: vec![0b101],
            block_mask: vec![],
            empty_sky_mask: vec![0b1],
            empty_block_mask: vec![0b111],
            sky_arrays: vec![vec![3u8; 2048]],
            block_arrays: vec![],
        };
        let mut chunk = Writer::new();
        write_level_chunk_with_light(&mut chunk, ChunkPos::new(0, 0), &[], &[], &light);
        let mut update = Writer::new();
        write_light_update(&mut update, ChunkPos::new(0, 0), &light);

        let chunk_bytes = chunk.into_vec();
        let update_bytes = update.into_vec();
        // 整块包 = id + i32 x + i32 z + heightmaps(1) + sections(1) + 实体数(1) + 光照体
        let chunk_light = &chunk_bytes[chunk_bytes.len() - (update_bytes.len() - 3)..];
        assert_eq!(chunk_light, &update_bytes[3..]);
    }

    #[test]
    fn system_chat_has_overlay_flag() {
        let mut w = Writer::new();
        write_system_chat(&mut w, &nbt::text_component("hi", None), true);
        let bytes = w.into_vec();
        assert_eq!(*bytes.last().unwrap(), 1);
        // 组件段是 NBT 而不是 JSON 字符串：id 后面紧跟 compound 的 0x0A
        assert_eq!(bytes[0], 0x79);
        assert_eq!(bytes[1], 0x0a);
    }

    // ---------- 多玩家同步 ----------

    #[test]
    fn player_info_update_layout() {
        let entry = PlayerInfoEntry {
            uuid: Uuid::offline_player("tester"),
            name: "tester".into(),
            game_mode: 1,
            listed: true,
            latency: 0,
            list_order: 0,
        };
        let mut w = Writer::new();
        write_player_info_update(&mut w, info_action::INITIAL, &[entry]);
        let bytes = w.into_vec();

        assert_eq!(bytes[0] as i32, ID_PLAY_PLAYER_INFO_UPDATE);
        // EnumSet 定长位域：ADD_PLAYER(1) | GAME_MODE(4) | LISTED(8) | LATENCY(16) = 0x1D
        assert_eq!(bytes[1], 0x1D);
        let mut r = Reader::new(&bytes[2..]);
        assert_eq!(r.varint().unwrap(), 1, "条目数");
        r.skip(16).unwrap(); // uuid
        assert_eq!(r.string(16).unwrap(), "tester");
        assert_eq!(r.varint().unwrap(), 0, "properties 空表");
        assert_eq!(r.varint().unwrap(), 1, "game mode");
        assert_eq!(r.u8().unwrap(), 1, "listed");
        assert_eq!(r.varint().unwrap(), 0, "latency");
        assert_eq!(r.remaining(), 0, "INITIAL 不该写 displayName / listOrder / hat");
    }

    #[test]
    fn player_info_update_all_actions_roundtrip() {
        let entry = PlayerInfoEntry {
            uuid: Uuid::offline_player("x"),
            name: "x".into(),
            game_mode: 3,
            listed: false,
            latency: 42,
            list_order: 7,
        };
        let mut w = Writer::new();
        write_player_info_update(&mut w, 0xFF, &[entry]);
        let bytes = w.into_vec();
        assert_eq!(bytes[1], 0xFF, "全 8 个 action 都要置位");
        let mut r = Reader::new(&bytes[2..]);
        assert_eq!(r.varint().unwrap(), 1);
        r.skip(16).unwrap();
        assert_eq!(r.string(16).unwrap(), "x");
        assert_eq!(r.varint().unwrap(), 0); // properties
        assert_eq!(r.u8().unwrap(), 0); // 无 chat session
        assert_eq!(r.varint().unwrap(), 3); // game mode
        assert_eq!(r.u8().unwrap(), 0); // listed=false
        assert_eq!(r.varint().unwrap(), 42); // latency
        assert_eq!(r.u8().unwrap(), 0); // displayName 为空
        assert_eq!(r.varint().unwrap(), 7); // listOrder
        assert_eq!(r.u8().unwrap(), 1); // hat
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn add_entity_matches_vanilla_layout() {
        let uuid = Uuid::offline_player("tester");
        let mut w = Writer::new();
        write_add_entity(
            &mut w,
            7,
            &uuid,
            entity_type::PLAYER,
            (0.5, 65.0, -1.5),
            90.0,
            0.0,
            90.0,
        );
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_ADD_ENTITY);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.varint().unwrap(), 7);
        assert_eq!(r.bytes(16).unwrap(), &uuid.as_bytes()[..]);
        assert_eq!(r.varint().unwrap(), 156, "minecraft:player = 156");
        assert_eq!(r.f64().unwrap(), 0.5);
        assert_eq!(r.f64().unwrap(), 65.0);
        assert_eq!(r.f64().unwrap(), -1.5);
        assert_eq!(r.u8().unwrap(), 0, "LpVec3 零速度只有 1 字节");
        assert_eq!(r.u8().unwrap(), pack_degrees(0.0), "xRot");
        assert_eq!(r.u8().unwrap(), pack_degrees(90.0), "yRot");
        assert_eq!(r.u8().unwrap(), pack_degrees(90.0), "yHeadRot");
        assert_eq!(r.varint().unwrap(), 0, "data");
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn remove_entities_lists_ids() {
        let mut w = Writer::new();
        write_remove_entities(&mut w, &[3, 200]);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_REMOVE_ENTITIES);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.varint().unwrap(), 2);
        assert_eq!(r.varint().unwrap(), 3);
        assert_eq!(r.varint().unwrap(), 200);
    }

    #[test]
    fn player_info_remove_lists_uuids() {
        let a = Uuid::offline_player("a");
        let b = Uuid::offline_player("b");
        let mut w = Writer::new();
        write_player_info_remove(&mut w, &[a, b]);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_PLAYER_INFO_REMOVE);
        assert_eq!(bytes[1], 2);
        assert_eq!(bytes.len(), 2 + 32);
    }

    #[test]
    fn teleport_entity_layout() {
        let mut w = Writer::new();
        write_teleport_entity(
            &mut w,
            9,
            (100.0, 70.0, -100.0),
            (0.0, 0.0, 0.0),
            180.0,
            -45.0,
            true,
        );
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_TELEPORT_ENTITY);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.varint().unwrap(), 9);
        assert_eq!(r.f64().unwrap(), 100.0);
        assert_eq!(r.f64().unwrap(), 70.0);
        assert_eq!(r.f64().unwrap(), -100.0);
        r.skip(24).unwrap(); // delta
        assert_eq!(r.f32().unwrap(), 180.0);
        assert_eq!(r.f32().unwrap(), -45.0);
        assert_eq!(r.i32().unwrap(), 0, "relatives 空集");
        assert_eq!(r.u8().unwrap(), 1, "onGround");
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn move_entity_pos_rot_packs_relative_units() {
        let mut w = Writer::new();
        write_move_entity_pos_rot(&mut w, 5, (1.0, -0.5, 0.25), 90.0, 0.0, true);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_MOVE_ENTITY_POS_ROT);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.varint().unwrap(), 5);
        assert_eq!(r.i16().unwrap(), 4096, "1 格 = 4096 单位");
        assert_eq!(r.i16().unwrap(), -2048);
        assert_eq!(r.i16().unwrap(), 1024);
        assert_eq!(r.u8().unwrap(), pack_degrees(90.0));
        assert_eq!(r.u8().unwrap(), 0);
        assert_eq!(r.u8().unwrap(), 1);
    }

    #[test]
    fn pack_degrees_matches_vanilla_formula() {
        assert_eq!(pack_degrees(0.0), 0);
        assert_eq!(pack_degrees(90.0), 64);
        assert_eq!(pack_degrees(180.0), 0x80);
        assert_eq!(pack_degrees(-90.0), 0xC0);
        assert_eq!(pack_degrees(359.0), 0xFF);
    }

    #[test]
    fn rotate_head_is_varint_plus_byte() {
        let mut w = Writer::new();
        write_rotate_head(&mut w, 300, 45.0);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_ROTATE_HEAD);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.varint().unwrap(), 300);
        assert_eq!(r.u8().unwrap(), pack_degrees(45.0));
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn forget_level_chunk_packs_chunk_pos_as_long() {
        let mut w = Writer::new();
        write_forget_level_chunk(&mut w, ChunkPos::new(3, -4));
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_PLAY_FORGET_LEVEL_CHUNK);
        let packed = i64::from_be_bytes(bytes[1..9].try_into().unwrap());
        assert_eq!(packed as i32, 3, "低 32 位是 x");
        assert_eq!((packed >> 32) as i32, -4, "高 32 位是 z");
    }

    #[test]
    fn chunk_batch_packets_have_expected_shape() {
        let mut w = Writer::new();
        write_chunk_batch_start(&mut w);
        assert_eq!(w.as_slice(), &[ID_PLAY_CHUNK_BATCH_START as u8], "start 无字段");

        let mut w = Writer::new();
        write_chunk_batch_finished(&mut w, 25);
        assert_eq!(w.as_slice(), &[ID_PLAY_CHUNK_BATCH_FINISHED as u8, 25]);
    }

    #[test]
    fn read_chat_message_takes_only_the_text() {
        // 真实包里正文后面还有 timestamp/salt/signature/lastSeen，解析器不该被它们绊倒
        let mut w = Writer::new();
        w.varint(crate::ids::ID_SB_PLAY_CHAT);
        w.string("hello world");
        w.i64(1_700_000_000_000); // timestamp
        w.i64(12345); // salt
        w.bool(false); // 无签名
        w.varint(0); // lastSeen offset
        w.varint(0); // lastSeen bitset 长度
        assert_eq!(read_chat_message(w.as_slice()).unwrap(), "hello world");
    }

    #[test]
    fn chat_component_is_an_nbt_compound() {
        let Tag::Compound(entries) = chat_component("Alice", "hi") else {
            panic!("聊天组件必须是 compound");
        };
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "text");
        assert_eq!(entries[0].1, Tag::str("<Alice> hi"));
    }

    #[test]
    fn chat_text_needs_no_escaping() {
        // 以前走 JSON 时这段能提前闭合 text 字段伪造 hoverEvent；
        // 现在字符串是「u16 长度 + 字节」，引号只是普通字节。
        let evil = r#"a","hoverEvent":{"action":"show_text","contents":"x"},"b":"#;
        let mut w = Writer::new();
        write_system_chat(&mut w, &chat_component(evil, evil), false);
        let bytes = w.as_slice();
        // 0x79 | 0A | 08 0004 "text" | u16 len + 原文 | 00 | 00(overlay)
        assert_eq!(bytes[0], 0x79);
        assert_eq!(bytes[1], 0x0a);
        assert_eq!(&bytes[2..3], &[0x08]);
        let len = u16::from_be_bytes([bytes[9], bytes[10]]) as usize;
        let expect = format!("<{evil}> {evil}");
        assert_eq!(len, expect.len());
        assert_eq!(&bytes[11..11 + len], expect.as_bytes());
        assert_eq!(&bytes[11 + len..], &[0x00, 0x00], "compound 结尾 + overlay=false");
    }

    #[test]
    fn empty_item_stack_is_a_single_zero() {
        let mut w = Writer::new();
        write_item_stack(&mut w, ItemStack::EMPTY);
        assert_eq!(w.as_slice(), &[0]);
    }

    #[test]
    fn item_stack_is_count_id_and_empty_patch() {
        // 64 个 stone（item id = 1，方块状态 1）
        let mut w = Writer::new();
        write_item_stack(&mut w, ItemStack::new(1, 64));
        assert_eq!(w.as_slice(), &[64, 1, 0, 0]);
    }

    #[test]
    fn set_player_inventory_layout() {
        // 快捷栏第 0 格放 64 个 stone
        let mut w = Writer::new();
        write_set_player_inventory(&mut w, 0, ItemStack::new(1, 64));
        let b = w.as_slice();
        assert_eq!(b[0], ID_PLAY_SET_PLAYER_INVENTORY as u8);
        assert_eq!(b[1], 0, "slot");
        assert_eq!(&b[2..], &[64, 1, 0, 0], "count | item | 空 patch");
    }

    #[test]
    fn set_player_inventory_can_clear_a_slot() {
        let mut w = Writer::new();
        write_set_player_inventory(&mut w, 8, ItemStack::EMPTY);
        assert_eq!(&w.as_slice()[1..], &[8, 0]);
    }

    #[test]
    fn use_item_on_roundtrip() {
        let pos = BlockPos::new(10, -60, -3);
        let mut w = Writer::new();
        write_sb_use_item_on(&mut w, pos, Direction::East, 7);
        let got = read_use_item_on(w.as_slice()).expect("应该能解出来");
        assert_eq!(
            got,
            UseItemOn { hand: 0, pos, face: Direction::East, sequence: 7 }
        );
    }

    #[test]
    fn use_item_on_rejects_unknown_face() {
        // face 越界（6）不能让服务端 panic 或错位放置
        let mut w = Writer::new();
        w.varint(crate::ids::ID_SB_PLAY_USE_ITEM_ON);
        w.varint(0);
        w.block_pos(BlockPos::new(0, 0, 0));
        w.varint(6);
        assert!(read_use_item_on(w.as_slice()).is_none());
    }

    #[test]
    fn read_set_carried_item_takes_the_short_slot() {
        let mut w = Writer::new();
        w.varint(crate::ids::ID_SB_PLAY_SET_CARRIED_ITEM);
        w.i16(7);
        assert_eq!(read_set_carried_item(w.as_slice()), Some(7));
    }

    #[test]
    fn read_set_creative_mode_slot_reads_a_plain_stack() {
        let mut w = Writer::new();
        w.varint(crate::ids::ID_SB_PLAY_SET_CREATIVE_MODE_SLOT);
        w.i16(38); // 快捷栏第 2 格
        write_item_stack(&mut w, ItemStack::new(1, 12));
        assert_eq!(
            read_set_creative_mode_slot(w.as_slice()),
            Some((38, ItemStack::new(1, 12)))
        );
    }

    #[test]
    fn read_item_stack_rejects_stacks_with_components() {
        // 带数据组件的物品（比如附魔书）我们不解析组件内容，宁可当空也不猜
        let mut w = Writer::new();
        w.varint(1); // count
        w.varint(5); // item
        w.varint(2); // 2 个 added component
        w.varint(0);
        let mut r = crate::reader::Reader::new(w.as_slice());
        assert!(read_item_stack(&mut r).is_none());
    }

    #[test]
    fn use_item_on_places_against_the_clicked_face() {
        let target = BlockPos::new(3, 5, 7);
        // 客户端点的是 target 的上面 → 新方块落在 target 正上方
        assert_eq!(target.relative(Direction::Up), BlockPos::new(3, 6, 7));
        assert_eq!(target.relative(Direction::Down), BlockPos::new(3, 4, 7));
        assert_eq!(target.relative(Direction::North), BlockPos::new(3, 5, 6));
        assert_eq!(target.relative(Direction::South), BlockPos::new(3, 5, 8));
        assert_eq!(target.relative(Direction::West), BlockPos::new(2, 5, 7));
        assert_eq!(target.relative(Direction::East), BlockPos::new(4, 5, 7));
    }
}
