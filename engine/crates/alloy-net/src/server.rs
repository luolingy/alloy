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
    let mut next_id = 1i32;
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let provider = Arc::clone(&provider);
                let peer = stream
                    .peer_addr()
                    .map(|a| a.to_string())
                    .unwrap_or_else(|_| "unknown".into());
                let player_id = next_id;
                next_id += 1;
                std::thread::spawn(move || {
                    if let Err(e) = handle_connection(stream, provider, player_id, log) {
                        log.info(format!("[alloy] {peer} 断开：{e}"));
                    }
                });
            }
            Err(e) => log.info(format!("[alloy] accept 失败：{e}")),
        }
    }
    Ok(())
}

/// 处理一条连接，直到断开。
pub fn handle_connection(
    stream: TcpStream,
    provider: Arc<dyn WorldProvider>,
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
    run_play(&mut conn, &provider, player_id, &name, uuid, log)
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

    conn.stream_mut()
        .set_read_timeout(Some(Duration::from_millis(50)))
        .map_err(|e| format!("设置读超时失败：{e}"))?;

    let mut last_keep_alive = Instant::now();
    let mut keep_alive_id: i64 = 1;

    loop {
        match conn.read_packet() {
            Ok(body) => {
                let id = first_varint(&body)?;
                match id {
                    ids::ID_SB_PLAY_ACCEPT_TELEPORTATION => {
                        let mut r = alloy_proto::Reader::new(&body[1..]);
                        let tid = r.varint().map_err(|e| e.to_string())?;
                        log.info(format!("[alloy] {name} 确认传送 #{tid}"));
                    }
                    ids::ID_SB_PLAY_KEEP_ALIVE => {
                        let mut r = alloy_proto::Reader::new(&body[1..]);
                        let kid = r.i64().map_err(|e| e.to_string())?;
                        log.info(format!("[alloy] {name} keep_alive 回应 {kid}"));
                    }
                    ids::ID_SB_PLAY_CHUNK_BATCH_RECEIVED => {
                        let mut r = alloy_proto::Reader::new(&body[1..]);
                        let desired = r.f32().map_err(|e| e.to_string())?;
                        log.info(format!("[alloy] {name} 请求区块批次大小 {desired}"));
                    }
                    ids::ID_SB_PLAY_CLIENT_INFORMATION => {}
                    ids::ID_SB_PLAY_PLAYER_LOADED => {
                        log.info(format!("[alloy] {name} 已加载出生区块"));
                    }
                    ids::ID_SB_PLAY_PONG => {}
                    ids::ID_SB_PLAY_MOVE_PLAYER_POS_ROT => {}
                    other => {
                        log.info(format!(
                            "[alloy] {name} 收到未处理包 id=0x{other:02x}"
                        ));
                    }
                }
            }
            Err(e) => match e {
                crate::frame::FrameError::Io(io)
                    if io.kind() == ErrorKind::WouldBlock || io.kind() == ErrorKind::TimedOut =>
                {
                    if last_keep_alive.elapsed() >= Duration::from_secs(15) {
                        let mut w = Writer::new();
                        playpkt::write_keep_alive(&mut w, keep_alive_id);
                        conn.write_packet(w.as_slice()).map_err(|e| describe_error(&e))?;
                        keep_alive_id += 1;
                        last_keep_alive = Instant::now();
                    }
                }
                other => return Err(describe_error(&other)),
            },
        }
    }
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
}
