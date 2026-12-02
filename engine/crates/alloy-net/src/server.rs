//! 服务端主循环：握手 → 状态/登录 → 配置 → 游戏。
//!
//! 这一层只管「协议状态机 + 收发」，世界内容由 [`WorldProvider`] 提供，
//! 这样 `alloy-server` 可以换世界实现而不用碰网络代码，测试里也能塞假世界。

use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use alloy_core::Uuid;
use alloy_proto::packets::config as cfg;
use alloy_proto::packets::play::{self as playpkt, SpawnInfo};
use alloy_proto::packets::{login as loginpkt, status};
use alloy_proto::{ids, Flow, Stage, Writer};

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
    /// 玩家进服事件（模组监听用），返回要额外发送的包。
    fn on_player_join(&self, _name: &str, _uuid: Uuid) -> Vec<Vec<u8>> {
        Vec::new()
    }
}

/// 简单日志器：默认打到 stdout，测试里可以关掉。
#[derive(Clone, Copy)]
pub struct LogLevel(pub bool);

impl LogLevel {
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

    // 无论怎么退出，都要从在线表里摘掉并通知别人
    let result = play_loop(
        conn,
        registry,
        &me,
        inbox,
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
        &format!(r#"{{"text":"{} 离开了游戏","color":"yellow"}}"#, me.name),
        false,
    );
    registry.broadcast(w.into_vec());
    log.info(format!("[alloy] {} 离开（在线 {} 人）", me.name, registry.len()));
}

/// play 阶段主循环：读客户端包 + 排空自己的收件箱。
fn play_loop(
    conn: &mut Connection<TcpStream>,
    registry: &Arc<PlayerRegistry>,
    me: &PeerInfo,
    inbox: std::sync::mpsc::Receiver<Vec<u8>>,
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
                        }
                    }
                    ids::ID_SB_PLAY_CLIENT_INFORMATION => {}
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
}
