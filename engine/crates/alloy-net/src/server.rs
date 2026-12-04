//! 服务端主循环：握手 → 状态/登录 → 配置 → 游戏。
//!
//! 这一层只管「协议状态机 + 收发」，世界内容由 [`WorldProvider`] 提供，
//! 这样 `alloy-server` 可以换世界实现而不用碰网络代码，测试里也能塞假世界。

use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use alloy_core::{ChunkPos, Direction, Uuid};
use alloy_proto::packets::config as cfg;
use alloy_proto::packets::play::{self as playpkt, ItemStack, SpawnInfo};
use alloy_proto::packets::{login as loginpkt, status};
use alloy_proto::{ids, nbt, Flow, Stage, Writer};

use crate::conn::{describe_error, describe_packet, Connection};
use crate::lobby::{PeerInfo, PlayerRegistry};

/// 协议版本（26.2）。
pub const PROTOCOL_VERSION: i32 = 776;
/// 版本名。
pub const VERSION_NAME: &str = "26.2";

/// 世界/服务端内容提供者。
pub trait WorldProvider: Send + Sync + 'static {
    fn motd(&self) -> String;
    fn max_players(&self) -> i32;
    fn view_distance(&self) -> i32;
    fn simulation_distance(&self) -> i32 {
        self.view_distance()
    }
    fn spawn_info(&self) -> SpawnInfo;
    /// 出生点（世界坐标）。
    fn spawn_position(&self) -> (f64, f64, f64);
    /// 配置阶段要下发的包（不含 finish_configuration，顺序由提供者决定）。
    fn config_packets(&self) -> Vec<Vec<u8>>;
    /// 进入 play 后的首批包（含 login / chunk / position 等）。
    fn play_intro(&self, player_id: i32, name: &str, uuid: Uuid) -> Vec<Vec<u8>>;
    /// 单独生成一个区块的 `level_chunk_with_light` 包（玩家走动时流式补发）。
    ///
    /// 返回 `None` 表示这个提供者不支持流式下发（默认实现），
    /// 那样玩家走出初始视距后就看不到新地形了。
    fn chunk_packet(&self, _pos: alloy_core::ChunkPos) -> Option<Vec<u8>> {
        None
    }
    /// 玩家挖掉一个方块，返回要广播的 `block_update` 包。
    ///
    /// 返回 `None` 表示这个世界不可修改（默认实现），服务端会忽略这次挖掘。
    fn break_block(&self, _pos: alloy_core::BlockPos) -> Option<Vec<u8>> {
        None
    }
    /// 玩家进服时塞进快捷栏的物品（最多 9 个，索引即槽位）。默认不给东西。
    ///
    /// 之所以要发物品：客户端只有在手上有方块物品时才会发 `use_item_on`，
    /// 空手右击不会产生任何放置包 —— 服务端就没机会响应。
    fn hotbar(&self) -> Vec<ItemStack> {
        Vec::new()
    }
    /// 玩家右击方块（放置 / 交互），返回要广播的 `block_update` 包。
    ///
    /// `held` 是那一刻服务端认为玩家手上的物品。返回 `None` 表示忽略。
    fn use_item_on(&self, _pos: alloy_core::BlockPos, _face: Direction, _held: ItemStack) -> Option<Vec<u8>> {
        None
    }
    /// 方块改动之后要补发的光照包（0～4 个区块）。
    ///
    /// 光照是跨区块的：改动落在区块边界时邻居靠边那一列也会变，
    /// 已经在世界里的客户端只收到 `block_update` 是不够的，光会停在改之前。
    /// 返回空表示「这个提供者不管光照」（默认实现）。
    fn light_updates(&self, _pos: alloy_core::BlockPos) -> Vec<Vec<u8>> {
        Vec::new()
    }
    /// 玩家进服事件（模组监听用），返回要额外发送的包。
    fn on_player_join(&self, _name: &str, _uuid: Uuid) -> Vec<Vec<u8>> {
        Vec::new()
    }
}

/// 服务端侧的快捷栏镜像。
///
/// 只镜像 9 格快捷栏 —— 我们不给玩家主背包/盔甲/副手内容，也不需要那些格子。
/// 客户端切槽位（`set_carried_item`）或（创造模式）改物品
/// （`set_creative_mode_slot`）时同步过来，放置方块时据此判断该放什么。
///
/// 为什么必须镜像：`use_item_on` 里**没有**物品信息，只有「点了哪个方块、哪个面」。
/// 手持物只能由服务端自己维护。
#[derive(Debug, Clone)]
pub struct Hotbar {
    slots: [ItemStack; 9],
    selected: usize,
}

impl Hotbar {
    /// 用进服时下发的物品初始化（多余 9 个的截断）。
    pub fn new(items: &[ItemStack]) -> Self {
        let mut slots = [ItemStack::EMPTY; 9];
        for (i, it) in items.iter().take(9).enumerate() {
            slots[i] = *it;
        }
        Hotbar { slots, selected: 0 }
    }

    /// 当前手持物品。
    pub fn held(&self) -> ItemStack {
        self.slots[self.selected]
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// 切换快捷栏槽位。越界返回 `false`（客户端发来的槽位不能全信）。
    pub fn select(&mut self, slot: i32) -> bool {
        if !(0..9).contains(&slot) {
            return false;
        }
        self.selected = slot as usize;
        true
    }

    /// 按 `InventoryMenu` 下标写一格：`36..=44` 对应快捷栏 `0..=8`。
    ///
    /// 其它下标（主背包、盔甲、副手）我们不下发也不跟踪，直接忽略。
    pub fn set_by_menu_slot(&mut self, menu_slot: i32, stack: ItemStack) -> bool {
        let Some(idx) = menu_slot.checked_sub(36) else {
            return false;
        };
        if !(0..9).contains(&idx) {
            return false;
        }
        self.slots[idx as usize] = stack;
        true
    }
}

/// 简单日志器：默认打到 stdout，测试里可以关掉。
#[derive(Clone, Copy)]
pub struct LogLevel(pub bool);impl LogLevel {
    pub const ON: LogLevel = LogLevel(true);
    pub const OFF: LogLevel = LogLevel(false);

    fn info(self, msg: impl AsRef<str>) {
        if self.0 {
            println!("{}", msg.as_ref());
        }
    }
}

/// 启动服务端（阻塞）。每个连接一个线程。
pub fn run_server(addr: &str, provider: Arc<dyn WorldProvider>, log: LogLevel) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr)?;
    log.info(format!("[alloy] 监听 {addr}（protocol {PROTOCOL_VERSION}）"));
    let registry = Arc::new(PlayerRegistry::new());
    let mut next_id = 1i32;
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let provider = Arc::clone(&provider);
                let registry = Arc::clone(&registry);
                let peer = stream
                    .peer_addr()
                    .map(|a| a.to_string())
                    .unwrap_or_else(|_| "unknown".into());
                let player_id = next_id;
                next_id += 1;
                std::thread::spawn(move || {
                    if let Err(e) =
                        handle_connection_with_registry(stream, provider, registry, player_id, log)
                    {
                        log.info(format!("[alloy] {peer} 断开：{e}"));
                    }
                });
            }
            Err(e) => log.info(format!("[alloy] accept 失败：{e}")),
        }
    }
    Ok(())
}

/// 处理一条连接（单连接场景；不与他人同步，测试用）。
pub fn handle_connection(
    stream: TcpStream,
    provider: Arc<dyn WorldProvider>,
    player_id: i32,
    log: LogLevel,
) -> Result<(), String> {
    handle_connection_with_registry(stream, provider, Arc::new(PlayerRegistry::new()), player_id, log)
}

/// 处理一条连接，直到断开。带在线玩家表，能与其他连接互相看见。
pub fn handle_connection_with_registry(
    stream: TcpStream,
    provider: Arc<dyn WorldProvider>,
    registry: Arc<PlayerRegistry>,
    player_id: i32,
    log: LogLevel,
) -> Result<(), String> {
    stream
        .set_nodelay(true)
        .map_err(|e| format!("设置 TCP_NODELAY 失败：{e}"))?;

    let peer = stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "unknown".into());
    let mut conn = Connection::new(stream, peer.clone());

    // ---------- 握手 ----------
    let body = conn.read_packet().map_err(|e| describe_error(&e))?;
    let (protocol, next_state) = parse_handshake(&body)?;
    log.info(format!(
        "[alloy] {peer} 握手 protocol={protocol} next_state={next_state}"
    ));
    if protocol != PROTOCOL_VERSION {
        // 客户端版本不符：直接断（真实客户端会显示「版本不兼容」）
        return Err(format!("协议版本不匹配：客户端 {protocol}，服务端 {PROTOCOL_VERSION}"));
    }

    if next_state == 1 {
        return handle_status(&mut conn, &provider, log);
    }
    if next_state != 2 {
        return Err(format!("未知 next_state={next_state}"));
    }

    // ---------- 登录 ----------
    let body = conn.read_packet().map_err(|e| describe_error(&e))?;
    let (name, claimed_uuid) = loginpkt::read_hello(&body).map_err(|e| e.to_string())?;
    // 离线模式：UUID 由名字派生，忽略客户端声称的值（与官方一致）
    let uuid = Uuid::offline_player(&name);
    log.info(format!(
        "[alloy] {peer} 登录 name={name} uuid={uuid}（客户端声称 {claimed_uuid}）"
    ));

    // ★ 顺序不能反：先 Set Compression（未压缩帧），再 Login Success（压缩帧）
    let mut w = Writer::new();
    loginpkt::write_set_compression(&mut w, ids::COMPRESSION_THRESHOLD);
    conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;
    conn.enable_compression(ids::COMPRESSION_THRESHOLD as u32);

    let mut w = Writer::new();
    loginpkt::write_login_success_with_process_session(&mut w, &uuid, &name);
    conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;
    log.info(format!("[alloy] {peer} 已发送 login_finished（{} 字节）", w.len()));

    // 客户端回 login_acknowledged
    let body = conn.read_packet().map_err(|e| describe_error(&e))?;
    let ack_id = first_varint(&body)?;
    if ack_id != ids::ID_SB_LOGIN_ACKNOWLEDGED {
        return Err(format!("期望 login_acknowledged，收到 {ack_id}"));
    }
    conn.set_stage(Stage::Configuration);
    log.info(format!("[alloy] {peer} 进入 configuration"));

    // ---------- 配置 ----------
    run_configuration(&mut conn, &provider, log)?;
    conn.set_stage(Stage::Play);
    log.info(format!("[alloy] {peer} 进入 play"));

    // ---------- 游戏 ----------
    run_play(&mut conn, &provider, &registry, player_id, &name, uuid, log)
}

fn handle_status(
    conn: &mut Connection<TcpStream>,
    provider: &Arc<dyn WorldProvider>,
    log: LogLevel,
) -> Result<(), String> {
    // status request（空包）
    let _ = conn.read_packet().map_err(|e| describe_error(&e))?;
    let json = status::status_json(VERSION_NAME, PROTOCOL_VERSION, provider.max_players(), 0, &provider.motd());
    let mut w = Writer::new();
    status::write_status_response(&mut w, &json);
    conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;

    // ping → pong
    let body = conn.read_packet().map_err(|e| describe_error(&e))?;
    let mut r = alloy_proto::Reader::new(&body);
    let id = r.varint().map_err(|e| e.to_string())?;
    if id == ids::ID_SB_STATUS_PING {
        let payload = r.i64().map_err(|e| e.to_string())?;
        let mut w = Writer::new();
        status::write_pong(&mut w, payload);
        conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;
    }
    log.info(format!("[alloy] {} status 完成", conn.peer()));
    Ok(())
}

fn run_configuration(
    conn: &mut Connection<TcpStream>,
    provider: &Arc<dyn WorldProvider>,
    log: LogLevel,
) -> Result<(), String> {
    // 1) 品牌 + 特性 + known packs 协商（由 provider 决定具体内容）
    let all = provider.config_packets();
    // 前 3 个是 brand / enabled_features / select_known_packs（见 alloy-world 的生成顺序），
    // 先发出去，等客户端回 select_known_packs 再发注册表 —— 与官方时序一致。
    let split = all.len().min(3);
    for p in &all[..split] {
        conn.write_packet(p).map_err(|e| describe_error(&e))?;
    }

    // 2) 等客户端 select_known_packs（同时应答 keep_alive/ping），最多等 3 秒
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut got_known_packs = false;
    while !got_known_packs && Instant::now() < deadline {
        match conn.read_packet() {
            Ok(body) => {
                let id = first_varint(&body)?;
                match id {
                    ids::ID_SB_CFG_SELECT_KNOWN_PACKS => {
                        let packs = cfg::read_select_known_packs(&body).map_err(|e| e.to_string())?;
                        log.info(format!("[alloy] 客户端声明 {} 个 known pack", packs.len()));
                        got_known_packs = true;
                    }
                    ids::ID_SB_CFG_KEEP_ALIVE => {}
                    ids::ID_SB_CFG_PONG => {}
                    ids::ID_SB_CFG_CLIENT_INFORMATION => {
                        log.info("[alloy] 收到 client_information");
                    }
                    other => log.info(format!("[alloy] 配置阶段收到未处理包 id={other}")),
                }
            }
            Err(e) => return Err(describe_error(&e)),
        }
    }
    if !got_known_packs {
        log.info("[alloy] 未收到 select_known_packs，继续下发全量注册表");
    }

    // 3) 注册表 + 标签
    for p in &all[split..] {
        conn.write_packet(p).map_err(|e| describe_error(&e))?;
    }

    // 4) finish_configuration
    let mut w = Writer::new();
    cfg::write_finish_configuration(&mut w);
    conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;

    // 5) 等客户端 finish_configuration
    loop {
        let body = conn.read_packet().map_err(|e| describe_error(&e))?;
        let id = first_varint(&body)?;
        match id {
            ids::ID_SB_CFG_FINISH_CONFIGURATION => return Ok(()),
            ids::ID_SB_CFG_KEEP_ALIVE | ids::ID_SB_CFG_PONG => {}
            other => log.info(format!("[alloy] 配置阶段收到未处理包 id={other}")),
        }
    }
}

fn run_play(
    conn: &mut Connection<TcpStream>,
    provider: &Arc<dyn WorldProvider>,
    registry: &Arc<PlayerRegistry>,
    player_id: i32,
    name: &str,
    uuid: Uuid,
    log: LogLevel,
) -> Result<(), String> {
    for p in provider.play_intro(player_id, name, uuid) {
        conn.write_packet(&p).map_err(|e| describe_error(&e))?;
    }
    for p in provider.on_player_join(name, uuid) {
        conn.write_packet(&p).map_err(|e| describe_error(&e))?;
    }

    // 快捷栏：一格一个包，只发非空的（空格客户端本来就是空的）
    let hotbar_items = provider.hotbar();
    let hotbar = Hotbar::new(&hotbar_items);
    for (slot, it) in hotbar_items.iter().take(9).enumerate() {
        if it.is_empty() {
            continue;
        }
        let mut w = Writer::new();
        playpkt::write_set_player_inventory(&mut w, slot as i32, *it);
        conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;
    }
    if hotbar_items.iter().any(|i| !i.is_empty()) {
        let mut w = Writer::new();
        playpkt::write_set_held_slot(&mut w, 0);
        conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;
    }

    // ---------- 进服同步 ----------
    let (spawn_x, spawn_y, spawn_z) = provider.spawn_position();
    let me = PeerInfo::new(player_id, name, uuid, (spawn_x, spawn_y, spawn_z));
    let (inbox, existing) = registry.join(me.clone());
    let view = provider.view_distance() as f64 * 16.0;

    // 1) 自己：先在 tab 列表里出现（客户端要靠这条知道自己是谁）
    let mut w = Writer::new();
    playpkt::write_player_info_update(&mut w, playpkt::info_action::INITIAL, &[info_entry(&me)]);
    conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;

    // 2) 已经在线的其他人：补 player_info + 在视距内的补 add_entity
    let mut spawned = 0usize;
    for other in &existing {
        let mut w = Writer::new();
        playpkt::write_player_info_update(&mut w, playpkt::info_action::INITIAL, &[info_entry(other)]);
        conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;

        if within(other.pos, me.pos, view) {
            let mut w = Writer::new();
            write_add_player(&mut w, other);
            conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;
            spawned += 1;
        }
    }

    // 3) 广播自己：别人要看到 tab 条目 + 世界里的实体
    let mut info_pkt = Writer::new();
    playpkt::write_player_info_update(&mut info_pkt, playpkt::info_action::INITIAL, &[info_entry(&me)]);
    let info_pkt = info_pkt.into_vec();

    let mut add_pkt = Writer::new();
    write_add_player(&mut add_pkt, &me);
    let add_pkt = add_pkt.into_vec();

    for other in &existing {
        if !within(other.pos, me.pos, view) {
            continue;
        }
        registry.send_to(other.entity_id, &[info_pkt.clone(), add_pkt.clone()]);
    }

    log.info(format!(
        "[alloy] {name} 进入世界（在线 {} 人，看到 {} 位其他玩家）",
        registry.len(),
        spawned
    ));

    conn.stream_mut()
        .set_read_timeout(Some(Duration::from_millis(50)))
        .map_err(|e| format!("设置读超时失败：{e}"))?;

    let mut last_keep_alive = Instant::now();
    let mut keep_alive_id: i64 = 1;
    let mut hotbar = hotbar;
    let mut stream = ChunkStream::new(
        ChunkPos::new((spawn_x as i32) >> 4, (spawn_z as i32) >> 4),
        provider.view_distance(),
    );

    // 无论怎么退出，都要从在线表里摘掉并通知别人
    let result = play_loop(
        conn,
        provider,
        registry,
        &me,
        inbox,
        &mut stream,
        &mut hotbar,
        &mut last_keep_alive,
        &mut keep_alive_id,
        log,
    );
    announce_leave(registry, &me, log);
    result
}

/// 玩家离开：从表里摘掉、移除实体、移除 tab 条目。
fn announce_leave(registry: &Arc<PlayerRegistry>, me: &PeerInfo, log: LogLevel) {
    if registry.leave(me.entity_id).is_none() {
        return; // 已经摘过了
    }
    let mut w = Writer::new();
    playpkt::write_remove_entities(&mut w, &[me.entity_id]);
    registry.broadcast_except(me.entity_id, w.into_vec());

    let mut w = Writer::new();
    playpkt::write_player_info_remove(&mut w, &[me.uuid]);
    registry.broadcast_except(me.entity_id, w.into_vec());

    let mut w = Writer::new();
    playpkt::write_system_chat(
        &mut w,
        &nbt::text_component(&format!("{} 离开了游戏", me.name), Some("yellow")),
        false,
    );
    registry.broadcast(w.into_vec());
    log.info(format!("[alloy] {} 离开（在线 {} 人）", me.name, registry.len()));
}

/// play 阶段主循环：读客户端包 + 排空自己的收件箱。
#[allow(clippy::too_many_arguments)]
fn play_loop(
    conn: &mut Connection<TcpStream>,
    provider: &Arc<dyn WorldProvider>,
    registry: &Arc<PlayerRegistry>,
    me: &PeerInfo,
    inbox: std::sync::mpsc::Receiver<Vec<u8>>,
    chunks: &mut ChunkStream,
    hotbar: &mut Hotbar,
    last_keep_alive: &mut Instant,
    keep_alive_id: &mut i64,
    log: LogLevel,
) -> Result<(), String> {
    loop {
        // 先把自己收件箱里的东西发完（别的玩家发来的同步包）
        loop {
            match inbox.try_recv() {
                Ok(packet) => conn.write_packet(&packet).map_err(|e| describe_error(&e))?,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err("收件箱已断开".into())
                }
            }
        }

        match conn.read_packet() {
            Ok(body) => {
                let id = first_varint(&body)?;
                match id {
                    ids::ID_SB_PLAY_ACCEPT_TELEPORTATION => {
                        let mut r = alloy_proto::Reader::new(&body[1..]);
                        let tid = r.varint().map_err(|e| e.to_string())?;
                        log.info(format!("[alloy] {} 确认传送 #{tid}", me.name));
                    }
                    ids::ID_SB_PLAY_KEEP_ALIVE => {
                        let mut r = alloy_proto::Reader::new(&body[1..]);
                        let kid = r.i64().map_err(|e| e.to_string())?;
                        log.info(format!("[alloy] {} keep_alive 回应 {kid}", me.name));
                    }
                    ids::ID_SB_PLAY_CHUNK_BATCH_RECEIVED => {
                        let mut r = alloy_proto::Reader::new(&body[1..]);
                        let desired = r.f32().map_err(|e| e.to_string())?;
                        log.info(format!("[alloy] {} 请求区块批次大小 {desired}", me.name));
                    }
                    ids::ID_SB_PLAY_MOVE_PLAYER_POS_ROT
                    | ids::ID_SB_PLAY_MOVE_PLAYER_POS
                    | ids::ID_SB_PLAY_MOVE_PLAYER_ROT
                    | ids::ID_SB_PLAY_MOVE_PLAYER_STATUS_ONLY => {
                        if let Some(mv) = parse_move(id, &body) {
                            sync_movement(registry, me, mv);
                            // 跨区块边界就补发新地形
                            if let Some(pos) = mv.pos {
                                let center =
                                    ChunkPos::new((pos.0.floor() as i32) >> 4, (pos.2.floor() as i32) >> 4);
                                for p in chunks.update(provider, center) {
                                    conn.write_packet(&p).map_err(|e| describe_error(&e))?;
                                }
                            }
                        }
                    }
                    ids::ID_SB_PLAY_CHAT => {
                        if let Some(text) = playpkt::read_chat_message(&body) {
                            let text = text.trim();
                            if !text.is_empty() {
                                log.info(format!("[alloy] <{}> {}", me.name, text));
                                let mut w = Writer::new();
                                playpkt::write_system_chat(
                                    &mut w,
                                    &playpkt::chat_component(&me.name, text),
                                    false,
                                );
                                // 聊天要发给自己，所以用 broadcast 而不是 broadcast_except
                                registry.broadcast(w.into_vec());
                            }
                        }
                    }
                    ids::ID_SB_PLAY_PLAYER_ACTION => {
                        if let Some((action, pos)) = playpkt::read_player_action(&body) {
                            if action == playpkt::ACTION_START_DESTROY_BLOCK {
                                match provider.break_block(pos) {
                                    Some(pkt) => {
                                        log.info(format!(
                                            "[alloy] {} 挖掉 ({}, {}, {})",
                                            me.name, pos.x, pos.y, pos.z
                                        ));
                                        // 挖掘者自己也要收（客户端在创造模式下是本地预测的，
                                        // 但别的玩家必须靠这个包才能看到变化）
                                        registry.broadcast(pkt);
                                        // 光照跟着变：贴边/角上会牵连邻居，逐个补发
                                        for light in provider.light_updates(pos) {
                                            registry.broadcast(light);
                                        }
                                    }
                                    None => log.info(format!(
                                        "[alloy] {} 试图挖掘 ({}, {}, {}) 但世界不可修改",
                                        me.name, pos.x, pos.y, pos.z
                                    )),
                                }
                            }
                        }
                    }
                    ids::ID_SB_PLAY_CLIENT_INFORMATION => {}
                    ids::ID_SB_PLAY_SET_CARRIED_ITEM => {
                        if let Some(slot) = playpkt::read_set_carried_item(&body) {
                            if hotbar.select(slot) {
                                log.info(format!("[alloy] {} 切到快捷栏 {slot}", me.name));
                            }
                        }
                    }
                    ids::ID_SB_PLAY_SET_CREATIVE_MODE_SLOT => {
                        if let Some((slot, stack)) = playpkt::read_set_creative_mode_slot(&body) {
                            if hotbar.set_by_menu_slot(slot, stack) {
                                log.info(format!(
                                    "[alloy] {} 创造模式改物品：菜单槽 {slot} → 物品 {} ×{}",
                                    me.name, stack.item, stack.count
                                ));
                            }
                        }
                    }
                    ids::ID_SB_PLAY_USE_ITEM_ON => {
                        if let Some(use_on) = playpkt::read_use_item_on(&body) {
                            let held = hotbar.held();
                            match provider.use_item_on(use_on.pos, use_on.face, held) {
                                Some(pkt) => {
                                    let target = use_on.pos.relative(use_on.face);
                                    log.info(format!(
                                        "[alloy] {} 在 ({}, {}, {}) 放置物品 {}",
                                        me.name, target.x, target.y, target.z, held.item
                                    ));
                                    registry.broadcast(pkt);
                                    // 放方块会把光挡住，同样要补发受影响区块的光照
                                    for light in provider.light_updates(target) {
                                        registry.broadcast(light);
                                    }
                                }
                                None => log.info(format!(
                                    "[alloy] {} 右击 ({}, {}, {}) 面 {:?}，手上物品 {} 放不下",
                                    me.name, use_on.pos.x, use_on.pos.y, use_on.pos.z,
                                    use_on.face, held.item
                                )),
                            }
                        }
                    }
                    ids::ID_SB_PLAY_PLAYER_LOADED => {
                        log.info(format!("[alloy] {} 已加载出生区块", me.name));
                    }
                    ids::ID_SB_PLAY_PONG | ids::ID_SB_PLAY_SWING => {}
                    other => {
                        log.info(format!("[alloy] {} 收到未处理包 id=0x{other:02x}", me.name));
                    }
                }
            }
            Err(e) => match e {
                crate::frame::FrameError::Io(io)
                    if io.kind() == ErrorKind::WouldBlock || io.kind() == ErrorKind::TimedOut =>
                {
                    if last_keep_alive.elapsed() >= Duration::from_secs(15) {
                        let mut w = Writer::new();
                        playpkt::write_keep_alive(&mut w, *keep_alive_id);
                        conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;
                        *keep_alive_id += 1;
                        *last_keep_alive = Instant::now();
                    }
                }
                other => return Err(describe_error(&other)),
            },
        }
    }
}

/// 一次移动更新的解析结果（缺省字段沿用旧值）。
#[derive(Debug, Clone, Copy)]
pub struct Movement {
    pub pos: Option<(f64, f64, f64)>,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub on_ground: bool,
}

/// 解析 4 种 `move_player` 变体。
///
/// 26.2 的字段序（javap 核对）：`Pos` = x,y,z(double) + flags(byte)；
/// `PosRot` = x,y,z + yRot,xRot(float) + flags；`Rot` = yRot,xRot + flags；
/// `StatusOnly` = flags。flags 的 bit0 = onGround，bit1 = horizontalCollision。
pub fn parse_move(packet_id: i32, body: &[u8]) -> Option<Movement> {
    let mut r = alloy_proto::Reader::new(&body[1..]);
    let mut mv = Movement {
        pos: None,
        yaw: None,
        pitch: None,
        on_ground: false,
    };
    match packet_id {
        ids::ID_SB_PLAY_MOVE_PLAYER_POS_ROT | ids::ID_SB_PLAY_MOVE_PLAYER_POS => {
            let x = r.f64().ok()?;
            let y = r.f64().ok()?;
            let z = r.f64().ok()?;
            mv.pos = Some((x, y, z));
            if packet_id == ids::ID_SB_PLAY_MOVE_PLAYER_POS_ROT {
                mv.yaw = Some(r.f32().ok()?);
                mv.pitch = Some(r.f32().ok()?);
            }
            mv.on_ground = r.u8().ok()? & 0x01 != 0;
        }
        ids::ID_SB_PLAY_MOVE_PLAYER_ROT => {
            mv.yaw = Some(r.f32().ok()?);
            mv.pitch = Some(r.f32().ok()?);
            mv.on_ground = r.u8().ok()? & 0x01 != 0;
        }
        ids::ID_SB_PLAY_MOVE_PLAYER_STATUS_ONLY => {
            mv.on_ground = r.u8().ok()? & 0x01 != 0;
        }
        _ => return None,
    }
    Some(mv)
}

/// 把一次移动转发给其他玩家。
///
/// 位移在 ±8 格以内用 `move_entity_pos_rot`（1/4096 精度，包小），
/// 否则退回 `teleport_entity`（i16 装不下）。
fn sync_movement(registry: &Arc<PlayerRegistry>, me: &PeerInfo, mv: Movement) {
    let Some(new_pos) = mv.pos else {
        // 只转了头：身体朝向用 move_entity_rot，头部用 rotate_head
        let yaw = mv.yaw.unwrap_or(me.yaw);
        let pitch = mv.pitch.unwrap_or(me.pitch);
        let mut w = Writer::new();
        playpkt::write_move_entity_rot(&mut w, me.entity_id, yaw, pitch, mv.on_ground);
        registry.broadcast_except(me.entity_id, w.into_vec());

        let mut w = Writer::new();
        playpkt::write_rotate_head(&mut w, me.entity_id, yaw);
        registry.broadcast_except(me.entity_id, w.into_vec());
        registry.update_movement(me.entity_id, me.pos, yaw, pitch, mv.on_ground);
        return;
    };

    let yaw = mv.yaw.unwrap_or(me.yaw);
    let pitch = mv.pitch.unwrap_or(me.pitch);
    let delta = (
        new_pos.0 - me.pos.0,
        new_pos.1 - me.pos.1,
        new_pos.2 - me.pos.2,
    );

    let packet = if delta.0.abs() < 8.0 && delta.1.abs() < 8.0 && delta.2.abs() < 8.0 {
        let mut w = Writer::new();
        if mv.yaw.is_some() || mv.pitch.is_some() {
            playpkt::write_move_entity_pos_rot(&mut w, me.entity_id, delta, yaw, pitch, mv.on_ground);
        } else {
            playpkt::write_move_entity_pos(&mut w, me.entity_id, delta, mv.on_ground);
        }
        w.into_vec()
    } else {
        let mut w = Writer::new();
        playpkt::write_teleport_entity(
            &mut w,
            me.entity_id,
            new_pos,
            (0.0, 0.0, 0.0),
            yaw,
            pitch,
            mv.on_ground,
        );
        w.into_vec()
    };

    registry.broadcast_except(me.entity_id, packet);
    registry.update_movement(me.entity_id, new_pos, yaw, pitch, mv.on_ground);
}

/// 区块流式下发状态：记住「已经发给这个玩家哪些区块」。
///
/// 玩家每跨一个区块边界就重算一次「新的视距方块 − 已发送」，只补差集；
/// 移出视距的区块发 `forget_level_chunk`，否则客户端内存会一直涨。
struct ChunkStream {
    center: ChunkPos,
    sent: std::collections::HashSet<ChunkPos>,
    radius: i32,
}

impl ChunkStream {
    /// 按 `play_intro` 实际发出的范围初始化（出生点周围 (2r+1)² 全发过）。
    fn new(center: ChunkPos, radius: i32) -> Self {
        let mut sent = std::collections::HashSet::new();
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                sent.insert(ChunkPos::new(center.x + dx, center.z + dz));
            }
        }
        ChunkStream {
            center,
            sent,
            radius,
        }
    }

    /// 玩家中心变到 `new_center`，返回这一跳要发出去的包（可能为空）。
    fn update(&mut self, provider: &Arc<dyn WorldProvider>, new_center: ChunkPos) -> Vec<Vec<u8>> {
        if new_center == self.center {
            return Vec::new();
        }
        self.center = new_center;

        let mut wanted = std::collections::HashSet::new();
        for dx in -self.radius..=self.radius {
            for dz in -self.radius..=self.radius {
                wanted.insert(ChunkPos::new(new_center.x + dx, new_center.z + dz));
            }
        }

        let mut out = Vec::new();

        // 1) 缓存中心跟着走（客户端据此判断哪些区块「该在」
        let mut w = Writer::new();
        playpkt::write_set_chunk_cache_center(&mut w, new_center.x, new_center.z);
        out.push(w.into_vec());

        // 2) 移出视距的：通知客户端丢弃
        for pos in self.sent.difference(&wanted) {
            let mut w = Writer::new();
            playpkt::write_forget_level_chunk(&mut w, *pos);
            out.push(w.into_vec());
        }

        // 3) 新进视距的：按距中心由近到远补发，近的先到，玩家不会掉进虚空
        let mut missing: Vec<ChunkPos> = wanted.difference(&self.sent).copied().collect();
        missing.sort_by_key(|p| p.distance(new_center));

        let mut batch = Vec::with_capacity(missing.len());
        let mut actually_sent = Vec::with_capacity(missing.len());
        for pos in &missing {
            if let Some(pkt) = provider.chunk_packet(*pos) {
                batch.push(pkt);
                actually_sent.push(*pos);
            }
        }
        if !batch.is_empty() {
            let mut w = Writer::new();
            playpkt::write_chunk_batch_start(&mut w);
            out.push(w.into_vec());
            out.extend(batch);
            let mut w = Writer::new();
            playpkt::write_chunk_batch_finished(&mut w, actually_sent.len() as i32);
            out.push(w.into_vec());
        }

        // 只有真正发出去的才算「已发送」，否则生成失败的区块会被永久跳过
        self.sent = wanted;
        for pos in missing {
            if !actually_sent.contains(&pos) {
                self.sent.remove(&pos);
            }
        }
        out
    }
}

fn info_entry(p: &PeerInfo) -> playpkt::PlayerInfoEntry {
    playpkt::PlayerInfoEntry {
        uuid: p.uuid,
        name: p.name.clone(),
        game_mode: p.game_mode,
        listed: true,
        latency: 0,
        list_order: 0,
    }
}

fn write_add_player(w: &mut Writer, p: &PeerInfo) {
    playpkt::write_add_entity(
        w,
        p.entity_id,
        &p.uuid,
        playpkt::entity_type::PLAYER,
        p.pos,
        p.yaw,
        p.pitch,
        p.yaw,
    );
}

/// 两个坐标是否在 `radius` 之内（只用水平距离，竖直方向世界很薄）。
fn within(a: (f64, f64, f64), b: (f64, f64, f64), radius: f64) -> bool {
    let dx = a.0 - b.0;
    let dz = a.2 - b.2;
    (dx * dx + dz * dz).sqrt() <= radius
}

/// 解析握手包，返回 (protocol, next_state)。
pub fn parse_handshake(body: &[u8]) -> Result<(i32, i32), String> {
    let mut r = alloy_proto::Reader::new(body);
    let id = r.varint().map_err(|e| e.to_string())?;
    if id != 0 {
        return Err(format!("不是握手包（id={id}）"));
    }
    let protocol = r.varint().map_err(|e| e.to_string())?;
    let _addr = r.string(255).map_err(|e| e.to_string())?;
    let _port = r.u16().map_err(|e| e.to_string())?;
    let next_state = r.varint().map_err(|e| e.to_string())?;
    Ok((protocol, next_state))
}

fn first_varint(body: &[u8]) -> Result<i32, String> {
    let mut r = alloy_proto::Reader::new(body);
    r.varint().map_err(|e| e.to_string())
}

/// 方便调试：把收到的包按名字打出来（探针用）。
pub fn log_packet(stage: Stage, body: &[u8], log: LogLevel) {
    log.info(format!("  ← {}", describe_packet(stage, Flow::Clientbound, body)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handshake(protocol: i32, next_state: i32) -> Vec<u8> {
        let mut w = Writer::new();
        w.varint(0);
        w.varint(protocol);
        w.string("localhost");
        w.u16(25565);
        w.varint(next_state);
        w.into_vec()
    }

    #[test]
    fn parse_handshake_reads_all_fields() {
        let body = handshake(776, 2);
        assert_eq!(parse_handshake(&body).unwrap(), (776, 2));
    }

    #[test]
    fn parse_handshake_rejects_wrong_id() {
        let mut w = Writer::new();
        w.varint(9);
        w.varint(776);
        w.string("x");
        w.u16(1);
        w.varint(2);
        assert!(parse_handshake(&w.into_vec()).is_err());
    }

    #[test]
    fn protocol_version_is_776() {
        assert_eq!(PROTOCOL_VERSION, 776);
        assert_eq!(VERSION_NAME, "26.2");
    }

    fn move_packet(id: i32, body: &[u8]) -> Vec<u8> {
        let mut w = Writer::new();
        w.varint(id);
        w.bytes(body);
        w.into_vec()
    }

    #[test]
    fn parse_move_pos_reads_coords_and_flags() {
        let mut w = Writer::new();
        w.f64(10.5);
        w.f64(64.0);
        w.f64(-3.25);
        w.u8(0x01); // onGround
        let pkt = move_packet(ids::ID_SB_PLAY_MOVE_PLAYER_POS, w.as_slice());

        let mv = parse_move(ids::ID_SB_PLAY_MOVE_PLAYER_POS, &pkt).unwrap();
        assert_eq!(mv.pos, Some((10.5, 64.0, -3.25)));
        assert_eq!(mv.yaw, None, "Pos 变体不带朝向");
        assert!(mv.on_ground);
    }

    #[test]
    fn parse_move_pos_rot_reads_angles() {
        let mut w = Writer::new();
        w.f64(1.0);
        w.f64(2.0);
        w.f64(3.0);
        w.f32(90.0);
        w.f32(-30.0);
        w.u8(0x00);
        let pkt = move_packet(ids::ID_SB_PLAY_MOVE_PLAYER_POS_ROT, w.as_slice());

        let mv = parse_move(ids::ID_SB_PLAY_MOVE_PLAYER_POS_ROT, &pkt).unwrap();
        assert_eq!(mv.pos, Some((1.0, 2.0, 3.0)));
        assert_eq!(mv.yaw, Some(90.0));
        assert_eq!(mv.pitch, Some(-30.0));
        assert!(!mv.on_ground);
    }

    #[test]
    fn parse_move_rot_has_no_position() {
        let mut w = Writer::new();
        w.f32(45.0);
        w.f32(10.0);
        w.u8(0x03); // onGround + horizontalCollision
        let pkt = move_packet(ids::ID_SB_PLAY_MOVE_PLAYER_ROT, w.as_slice());

        let mv = parse_move(ids::ID_SB_PLAY_MOVE_PLAYER_ROT, &pkt).unwrap();
        assert_eq!(mv.pos, None);
        assert_eq!(mv.yaw, Some(45.0));
        assert!(mv.on_ground, "只取 bit0，bit1 是 horizontalCollision");
    }

    #[test]
    fn parse_move_status_only_reads_flag() {
        let pkt = move_packet(ids::ID_SB_PLAY_MOVE_PLAYER_STATUS_ONLY, &[0x01]);
        let mv = parse_move(ids::ID_SB_PLAY_MOVE_PLAYER_STATUS_ONLY, &pkt).unwrap();
        assert_eq!(mv.pos, None);
        assert_eq!(mv.yaw, None);
        assert!(mv.on_ground);
    }

    #[test]
    fn parse_move_rejects_unknown_id() {
        assert!(parse_move(0x7FFF, &[0x00]).is_none());
    }

    // ---------- 区块流式下发 ----------

    struct FakeWorld;

    impl WorldProvider for FakeWorld {
        fn motd(&self) -> String {
            "fake".into()
        }
        fn max_players(&self) -> i32 {
            1
        }
        fn view_distance(&self) -> i32 {
            1
        }
        fn spawn_info(&self) -> SpawnInfo {
            SpawnInfo::default()
        }
        fn spawn_position(&self) -> (f64, f64, f64) {
            (0.0, 64.0, 0.0)
        }
        fn config_packets(&self) -> Vec<Vec<u8>> {
            Vec::new()
        }
        fn play_intro(&self, _: i32, _: &str, _: Uuid) -> Vec<Vec<u8>> {
            Vec::new()
        }
        fn chunk_packet(&self, pos: ChunkPos) -> Option<Vec<u8>> {
            let mut w = Writer::new();
            w.varint(ids::ID_PLAY_LEVEL_CHUNK_WITH_LIGHT);
            w.i32(pos.x);
            w.i32(pos.z);
            Some(w.into_vec())
        }
    }

    #[test]
    fn chunk_stream_initial_covers_square() {
        let s = ChunkStream::new(ChunkPos::new(0, 0), 1);
        assert_eq!(s.sent.len(), 9, "视距 1 → 3×3");
    }

    #[test]
    fn chunk_stream_no_packets_when_center_unchanged() {
        let world: Arc<dyn WorldProvider> = Arc::new(FakeWorld);
        let mut s = ChunkStream::new(ChunkPos::new(0, 0), 1);
        assert!(s.update(&world, ChunkPos::new(0, 0)).is_empty());
    }

    #[test]
    fn chunk_stream_sends_only_the_difference() {
        let world: Arc<dyn WorldProvider> = Arc::new(FakeWorld);
        let mut s = ChunkStream::new(ChunkPos::new(0, 0), 1);
        let packets = s.update(&world, ChunkPos::new(1, 0));

        let forgets = packets
            .iter()
            .filter(|p| p[0] as i32 == ids::ID_PLAY_FORGET_LEVEL_CHUNK)
            .count();
        let chunks = packets
            .iter()
            .filter(|p| p[0] as i32 == ids::ID_PLAY_LEVEL_CHUNK_WITH_LIGHT)
            .count();
        assert_eq!(forgets, 3, "x=-1 那一列移出视距");
        assert_eq!(chunks, 3, "x=2 那一列新进视距");
        assert_eq!(s.sent.len(), 9, "视距范围大小不变");

        // 顺序：先 cache_center，再 forget，再批次
        assert_eq!(packets[0][0] as i32, ids::ID_PLAY_SET_CHUNK_CACHE_CENTER);
        let start = packets
            .iter()
            .position(|p| p[0] as i32 == ids::ID_PLAY_CHUNK_BATCH_START)
            .unwrap();
        let finished = packets
            .iter()
            .position(|p| p[0] as i32 == ids::ID_PLAY_CHUNK_BATCH_FINISHED)
            .unwrap();
        assert!(start < finished);
        let mut r = alloy_proto::Reader::new(&packets[finished][1..]);
        assert_eq!(r.varint().unwrap(), 3, "批次里报的数量要和实际发的一致");
    }

    #[test]
    fn chunk_stream_skips_unavailable_chunks() {
        struct NoChunks;
        impl WorldProvider for NoChunks {
            fn motd(&self) -> String {
                "none".into()
            }
            fn max_players(&self) -> i32 {
                1
            }
            fn view_distance(&self) -> i32 {
                1
            }
            fn spawn_info(&self) -> SpawnInfo {
                SpawnInfo::default()
            }
            fn spawn_position(&self) -> (f64, f64, f64) {
                (0.0, 64.0, 0.0)
            }
            fn config_packets(&self) -> Vec<Vec<u8>> {
                Vec::new()
            }
            fn play_intro(&self, _: i32, _: &str, _: Uuid) -> Vec<Vec<u8>> {
                Vec::new()
            }
        }
        let world: Arc<dyn WorldProvider> = Arc::new(NoChunks);
        let mut s = ChunkStream::new(ChunkPos::new(0, 0), 1);
        let packets = s.update(&world, ChunkPos::new(1, 0));
        assert!(
            packets.iter().all(|p| p[0] as i32 != ids::ID_PLAY_CHUNK_BATCH_START),
            "一个区块都发不出去时不该发空批次"
        );
        assert_eq!(s.sent.len(), 6, "没发出去的区块不能被记成已发送");
    }

    // ---- 快捷栏镜像 ----

    fn hotbar_with(items: &[ItemStack]) -> Hotbar {
        Hotbar::new(items)
    }

    #[test]
    fn hotbar_starts_on_slot_zero() {
        let h = hotbar_with(&[ItemStack::new(1, 64), ItemStack::new(10, 64)]);
        assert_eq!(h.selected(), 0);
        assert_eq!(h.held(), ItemStack::new(1, 64));
    }

    #[test]
    fn hotbar_select_rejects_out_of_range() {
        let mut h = hotbar_with(&[ItemStack::new(1, 64)]);
        assert!(h.select(8));
        assert_eq!(h.selected(), 8);
        assert!(!h.select(9), "只有 9 格");
        assert!(!h.select(-1));
        assert_eq!(h.selected(), 8, "非法槽位不能改状态");
    }

    #[test]
    fn hotbar_pads_short_input_and_truncates_long_input() {
        let many: Vec<ItemStack> = (0..20).map(|i| ItemStack::new(i, 1)).collect();
        let mut h = hotbar_with(&many);
        // 超出 9 个的部分丢掉
        h.select(8);
        assert_eq!(h.held(), ItemStack::new(8, 1));
        // 不足 9 个的部分是空的
        let h = hotbar_with(&[ItemStack::new(1, 1)]);
        let mut h = h;
        h.select(5);
        assert!(h.held().is_empty());
    }

    #[test]
    fn creative_menu_slot_maps_hotbar_36_to_44() {
        let mut h = hotbar_with(&[]);
        assert!(h.set_by_menu_slot(36, ItemStack::new(1, 64)));
        assert_eq!(h.held(), ItemStack::new(1, 64), "菜单 36 = 快捷栏 0");
        assert!(h.set_by_menu_slot(44, ItemStack::new(2, 3)));
        h.select(8);
        assert_eq!(h.held(), ItemStack::new(2, 3), "菜单 44 = 快捷栏 8");
    }

    #[test]
    fn creative_menu_slot_ignores_non_hotbar() {
        let mut h = hotbar_with(&[]);
        // 主背包 / 盔甲 / 副手我们不下发也不跟踪
        for slot in [0, 9, 35, 45, 46, -1] {
            assert!(!h.set_by_menu_slot(slot, ItemStack::new(1, 64)), "槽位 {slot} 不该被接受");
        }
        assert!(h.held().is_empty());
    }

    #[test]
    fn creative_slot_can_clear_a_slot() {
        let mut h = hotbar_with(&[ItemStack::new(1, 64)]);
        assert!(h.set_by_menu_slot(36, ItemStack::EMPTY));
        assert!(h.held().is_empty());
    }
}
