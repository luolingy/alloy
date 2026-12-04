//! 探针客户端：模拟一个真实客户端走完 握手 → 登录 → 配置 → 游戏，
//! 把收到的每一帧都记下来。
//!
//! 它是整个项目的「眼睛」：既用来对着官方服务端抓包取真值，也用来验收我们自己的服务端。

use std::io::ErrorKind;
use std::net::TcpStream;
use std::time::{Duration, Instant};

use alloy_core::Uuid;
use alloy_proto::packets::config as cfg;
use alloy_proto::packets::login as loginpkt;
use alloy_proto::packets::play as playpkt;
use alloy_proto::{ids, Flow, Reader, Stage, Writer};

use crate::conn::Connection;
use crate::frame::FrameError;

/// 收到的一帧。
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub stage: Stage,
    pub flow: Flow,
    pub id: i32,
    pub payload: Vec<u8>,
}

impl CapturedFrame {
    /// 包名（取自官方包表）。
    pub fn name(&self) -> &'static str {
        alloy_proto::generated_packets::name_of(self.stage, self.flow, self.id).unwrap_or("<未知>")
    }
}

/// 帧日志：按顺序记录收到的包，可导出成抓包证据格式。
#[derive(Debug, Default, Clone)]
pub struct FrameLog {
    pub frames: Vec<CapturedFrame>,
}

impl FrameLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, stage: Stage, flow: Flow, id: i32, payload: Vec<u8>) {
        self.frames.push(CapturedFrame {
            stage,
            flow,
            id,
            payload,
        });
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// 某阶段收到的包数量。
    pub fn count_in_stage(&self, stage: Stage) -> usize {
        self.frames.iter().filter(|f| f.stage == stage).count()
    }

    /// 某阶段某个 id 出现的次数。
    pub fn count_id(&self, stage: Stage, id: i32) -> usize {
        self.frames
            .iter()
            .filter(|f| f.stage == stage && f.id == id)
            .count()
    }

    /// 导出 `index.tsv`（seq / phase / dir / id / len / offset）。
    pub fn dump_index(&self) -> String {
        let mut out = String::from("seq\tphase\tdir\tid\tlen\toffset\n");
        let mut offset = 0usize;
        for (i, f) in self.frames.iter().enumerate() {
            let phase = match f.stage {
                Stage::Login => "login",
                Stage::Configuration => "config",
                Stage::Play => "play",
                Stage::Status => "status",
                Stage::Handshake => "handshake",
            };
            let dir = match f.flow {
                Flow::Clientbound => "s2c",
                Flow::Serverbound => "c2s",
            };
            out.push_str(&format!(
                "{i}\t{phase}\t{dir}\t{}\t{}\t{}\n",
                f.id,
                f.payload.len(),
                offset
            ));
            offset += f.payload.len();
        }
        out
    }

    /// 导出 `frames.bin`（所有帧体按顺序拼接）。
    pub fn dump_frames(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for f in &self.frames {
            out.extend_from_slice(&f.payload);
        }
        out
    }
}

/// 进服结果。
#[derive(Debug, Clone, Default)]
pub struct JoinReport {
    pub joined: bool,
    /// 登录成功的 UUID。
    pub uuid: Option<Uuid>,
    /// 登录包里的 sessionId（26.2 新增字段）。
    pub session_id: Option<Uuid>,
    /// login_finished 的原始长度（名字 10 字符时应为 45）。
    pub login_finished_len: usize,
    /// play 阶段收到的区块包数量。
    pub chunks: usize,
    /// 服务端分配的 entity id。
    pub player_id: Option<i32>,
    /// 出生位置。
    pub position: Option<(f64, f64, f64)>,
    /// tab 列表里出现过的玩家名（`player_info_update` 的 ADD_PLAYER 部分）。
    pub tab: Vec<String>,
    /// 收到 `add_entity` 的实体 id（多玩家同步是否生效）。
    pub entities: Vec<i32>,
    /// 收到 `remove_entities` 的实体 id。
    pub removed_entities: Vec<i32>,
    /// 收到 `player_info_remove` 的 UUID。
    pub tab_removed: Vec<Uuid>,
    /// 收到 `forget_level_chunk` 的数量（流式下发把移出视距的区块丢掉）。
    pub forgotten_chunks: usize,
    /// 收到 `move_entity*` / `teleport_entity` 的次数。
    pub entity_moves: usize,
    /// 收到 `system_chat` 的 JSON 组件（用于验证聊天广播）。
    pub chats: Vec<String>,
    /// 收到 `block_update` 的 `(坐标, 状态 id)`。
    pub block_updates: Vec<((i32, i32, i32), i32)>,
    /// 服务端下发的快捷栏内容：`(槽位, (物品 id, 数量))`。
    pub hotbar: Vec<(i32, (i32, i32))>,
    /// 服务端下发的选中槽位（`set_held_slot`）。
    pub held_slot: Option<i32>,
    /// 停止原因。
    pub stop_reason: String,
}

/// 探针客户端。
pub struct ProbeClient {
    conn: Connection<TcpStream>,
    log: FrameLog,
    /// 进服后要走到这个位置（用于验证「移动能广播给其他玩家」）。
    walk_to: Option<(f64, f64, f64)>,
    /// 进服后要发的一句话（用于验证聊天广播）。
    say: Option<String>,
    /// 进服后要挖掉的方块（用于验证方块更新广播）。
    break_at: Option<alloy_core::BlockPos>,
    /// 进服后要放置的方块：`(点哪个方块, 点哪个面)`。
    place_at: Option<(alloy_core::BlockPos, alloy_core::Direction)>,
}

impl ProbeClient {
    /// 建立 TCP 连接。
    pub fn connect(addr: &str) -> std::io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        stream.set_nodelay(true)?;
        Ok(ProbeClient {
            conn: Connection::new(stream, addr.to_string()),
            log: FrameLog::new(),
            walk_to: None,
            say: None,
            break_at: None,
            place_at: None,
        })
    }

    /// 进服并收到出生位置后，往这个坐标走一步（发 `move_player_pos_rot`）。
    pub fn walk_to(&mut self, pos: (f64, f64, f64)) {
        self.walk_to = Some(pos);
    }

    /// 进服后发一条聊天。
    pub fn say(&mut self, message: impl Into<String>) {
        self.say = Some(message.into());
    }

    /// 进服后挖掉一个方块。
    pub fn break_block(&mut self, pos: alloy_core::BlockPos) {
        self.break_at = Some(pos);
    }

    /// 进服后右击某个方块的某个面（放方块）。
    pub fn place_block(&mut self, pos: alloy_core::BlockPos, face: alloy_core::Direction) {
        self.place_at = Some((pos, face));
    }

    pub fn frames(&self) -> &[CapturedFrame] {
        &self.log.frames
    }

    pub fn log(&self) -> &FrameLog {
        &self.log
    }

    /// 设置 socket 读超时（探针需要靠超时判断「对端一段时间没发东西」）。
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.conn.stream().set_read_timeout(timeout)
    }

    fn record(&mut self, stage: Stage, payload: &[u8]) -> Result<i32, String> {
        let mut r = Reader::new(payload);
        let id = r.varint().map_err(|e| e.to_string())?;
        self.log.push(stage, Flow::Clientbound, id, payload.to_vec());
        Ok(id)
    }

    fn read(&mut self, stage: Stage) -> Result<(i32, Vec<u8>), String> {
        let payload = self.conn.read_packet().map_err(|e| e.to_string())?;
        let id = self.record(stage, &payload)?;
        Ok((id, payload))
    }

    fn send(&mut self, payload: &[u8]) -> Result<(), String> {
        self.conn.write_packet(payload).map_err(|e| e.to_string())
    }

    /// 发握手包。
    pub fn handshake(&mut self, next_state: Stage) -> Result<(), String> {
        let mut w = Writer::new();
        w.varint(0);
        w.varint(crate::server::PROTOCOL_VERSION);
        w.string("127.0.0.1");
        w.u16(25565);
        w.varint(next_state.next_state_value());
        self.send(w.as_slice())
    }

    /// status 查询，返回 (JSON, 往返毫秒)。
    pub fn status(&mut self) -> Result<(String, u128), String> {
        self.handshake(Stage::Status)?;
        let mut w = Writer::new();
        w.varint(ids::ID_SB_STATUS_REQUEST);
        self.send(w.as_slice())?;

        let (id, body) = self.read(Stage::Status)?;
        if id != ids::ID_STATUS_RESPONSE {
            return Err(format!("期望 status_response，收到 {id}"));
        }
        let mut r = Reader::new(&body[1..]);
        let json = r.string(32767).map_err(|e| e.to_string())?;

        let mut w = Writer::new();
        w.varint(ids::ID_SB_STATUS_PING);
        w.i64(0x1234_5678);
        let start = Instant::now();
        self.send(w.as_slice())?;
        let (id, _) = self.read(Stage::Status)?;
        if id != ids::ID_STATUS_PONG {
            return Err(format!("期望 pong_response，收到 {id}"));
        }
        Ok((json, start.elapsed().as_millis()))
    }

    /// 走完整条进服链路。
    pub fn join(
        &mut self,
        name: &str,
        idle: Duration,
        max_duration: Duration,
    ) -> Result<JoinReport, String> {
        let mut report = JoinReport::default();
        let deadline = Instant::now() + max_duration;
        // 让读操作可超时，才能实现 idle 判定
        self.set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(|e| e.to_string())?;

        // ---- 登录 ----
        self.handshake(Stage::Login)?;
        let mut w = Writer::new();
        loginpkt::write_hello(&mut w, name, &Uuid::offline_player(name));
        self.send(w.as_slice())?;

        // Set Compression
        let (id, body) = self.read(Stage::Login)?;
        if id != ids::ID_LOGIN_COMPRESSION {
            return Err(format!("期望 set_compression(3)，收到 {id}"));
        }
        let mut r = Reader::new(&body[1..]);
        let threshold = r.varint().map_err(|e| e.to_string())?;
        self.conn.enable_compression(threshold as u32);

        // Login Success
        let (id, body) = self.read(Stage::Login)?;
        if id != ids::ID_LOGIN_FINISHED {
            return Err(format!("期望 login_finished(2)，收到 {id}"));
        }
        report.login_finished_len = body.len();
        let mut r = Reader::new(&body[1..]);
        let uuid = r.uuid().map_err(|e| e.to_string())?;
        let _name = r.string(16).map_err(|e| e.to_string())?;
        let props = r.varint().map_err(|e| e.to_string())?;
        for _ in 0..props {
            let _ = r.string(32767);
            let _ = r.string(32767);
            let _ = r.bool();
        }
        let session_id = r.uuid().ok();
        report.uuid = Some(uuid);
        report.session_id = session_id;
        if session_id.is_none() {
            return Err("login_finished 缺少 sessionId（26.2 必填）".into());
        }

        let mut w = Writer::new();
        loginpkt::write_login_acknowledged(&mut w);
        self.send(w.as_slice())?;

        // ---- 配置 ----
        let mut sent_client_info = false;
        loop {
            if Instant::now() > deadline {
                report.stop_reason = "配置阶段超时".into();
                return Ok(report);
            }
            let (id, body) = match self.read(Stage::Configuration) {
                Ok(v) => v,
                Err(e) => {
                    report.stop_reason = format!("配置阶段断开：{e}");
                    return Ok(report);
                }
            };
            match id {
                ids::ID_CFG_SELECT_KNOWN_PACKS => {
                    // 回 0 个已知数据包，逼服务端发全量注册表
                    let mut w = Writer::new();
                    cfg::write_sb_select_known_packs(&mut w, &[]);
                    self.send(w.as_slice())?;
                }
                ids::ID_CFG_KEEP_ALIVE => {
                    let mut r = Reader::new(&body[1..]);
                    let kid = r.i64().map_err(|e| e.to_string())?;
                    let mut w = Writer::new();
                    cfg::write_sb_keep_alive(&mut w, kid);
                    self.send(w.as_slice())?;
                }
                ids::ID_CFG_PING => {
                    let mut r = Reader::new(&body[1..]);
                    let pid = r.i32().map_err(|e| e.to_string())?;
                    let mut w = Writer::new();
                    cfg::write_sb_pong(&mut w, pid);
                    self.send(w.as_slice())?;
                }
                ids::ID_CFG_FINISH_CONFIGURATION => {
                    let mut w = Writer::new();
                    cfg::write_sb_finish_configuration(&mut w);
                    self.send(w.as_slice())?;
                    break;
                }
                _ => {}
            }
            // client_information 不能和 login_acknowledged 挤在同一次读取里发，
            // 所以等收到第一个配置包之后再发。
            if !sent_client_info {
                let mut w = Writer::new();
                cfg::write_client_information(&mut w, &cfg::ClientInformation::default());
                self.send(w.as_slice())?;
                sent_client_info = true;
            }
        }

        // ---- 游戏 ----
        let mut last_rx = Instant::now();
        loop {
            if Instant::now() > deadline {
                report.stop_reason = "达到最大时长".into();
                break;
            }
            match self.conn.read_packet() {
                Ok(payload) => {
                    let id = self.record(Stage::Play, &payload)?;
                    last_rx = Instant::now();
                    match id {
                        ids::ID_PLAY_LOGIN => {
                            let mut r = Reader::new(&payload[1..]);
                            report.player_id = r.i32().ok();
                            report.joined = true;
                        }
                        ids::ID_PLAY_LEVEL_CHUNK_WITH_LIGHT => {
                            report.chunks += 1;
                        }
                        ids::ID_PLAY_SYSTEM_CHAT => {
                            let mut r = Reader::new(&payload[1..]);
                            if let Ok(tag) = alloy_proto::nbt::read_network_nbt(&mut r) {
                                report.chats.push(component_to_text(&tag));
                            }
                        }
                        ids::ID_PLAY_FORGET_LEVEL_CHUNK => {
                            report.forgotten_chunks += 1;
                        }
                        ids::ID_PLAY_BLOCK_UPDATE => {
                            let mut r = Reader::new(&payload[1..]);
                            if let (Ok(p), Ok(state)) = (r.block_pos(), r.varint()) {
                                report.block_updates.push(((p.x, p.y, p.z), state));
                            }
                        }
                        ids::ID_PLAY_SET_PLAYER_INVENTORY => {
                            let mut r = Reader::new(&payload[1..]);
                            if let Ok(slot) = r.varint() {
                                if let Some(stack) = playpkt::read_item_stack(&mut r) {
                                    report.hotbar.push((slot, (stack.item, stack.count)));
                                }
                            }
                        }
                        ids::ID_PLAY_SET_HELD_SLOT => {
                            let mut r = Reader::new(&payload[1..]);
                            report.held_slot = r.varint().ok();
                        }
                        ids::ID_PLAY_PLAYER_POSITION => {
                            let mut r = Reader::new(&payload[1..]);
                            let tid = r.varint().map_err(|e| e.to_string())?;
                            let x = r.f64().map_err(|e| e.to_string())?;
                            let y = r.f64().map_err(|e| e.to_string())?;
                            let z = r.f64().map_err(|e| e.to_string())?;
                            report.position = Some((x, y, z));
                            let mut w = Writer::new();
                            w.varint(ids::ID_SB_PLAY_ACCEPT_TELEPORTATION);
                            w.varint(tid);
                            self.send(w.as_slice())?;

                            // 出生点确认后走一步，让别的玩家收到移动同步
                            if let Some(target) = self.walk_to.take() {
                                let mut w = Writer::new();
                                w.varint(ids::ID_SB_PLAY_MOVE_PLAYER_POS_ROT);
                                w.f64(target.0);
                                w.f64(target.1);
                                w.f64(target.2);
                                w.f32(90.0); // yRot
                                w.f32(0.0); // xRot
                                w.u8(0x01); // onGround
                                self.send(w.as_slice())?;
                            }

                            if let Some(msg) = self.say.take() {
                                let mut w = Writer::new();
                                let now = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis() as i64)
                                    .unwrap_or(0);
                                playpkt::write_sb_chat(&mut w, &msg, now);
                                self.send(w.as_slice())?;
                            }

                            if let Some(pos) = self.break_at.take() {
                                let mut w = Writer::new();
                                playpkt::write_sb_player_action(
                                    &mut w,
                                    playpkt::ACTION_START_DESTROY_BLOCK,
                                    pos,
                                );
                                self.send(w.as_slice())?;
                            }

                            if let Some((pos, face)) = self.place_at.take() {
                                let mut w = Writer::new();
                                playpkt::write_sb_use_item_on(&mut w, pos, face, 1);
                                self.send(w.as_slice())?;
                            }
                        }
                        ids::ID_PLAY_KEEP_ALIVE => {
                            let mut r = Reader::new(&payload[1..]);
                            let kid = r.i64().map_err(|e| e.to_string())?;
                            let mut w = Writer::new();
                            w.varint(ids::ID_SB_PLAY_KEEP_ALIVE);
                            w.i64(kid);
                            self.send(w.as_slice())?;
                        }
                        ids::ID_PLAY_GAME_EVENT => {
                            let mut r = Reader::new(&payload[1..]);
                            if let (Ok(ev), Ok(_)) = (r.u8(), r.f32()) {
                                if ev == 13 {
                                    let mut w = Writer::new();
                                    w.varint(ids::ID_SB_PLAY_PLAYER_LOADED);
                                    self.send(w.as_slice())?;
                                }
                            }
                        }
                        ids::ID_PLAY_DISCONNECT => {
                            let mut r = Reader::new(&payload[1..]);
                            let reason = r.string(32767).unwrap_or_default();
                            report.stop_reason = format!("服务端踢出：{reason}");
                            break;
                        }
                        ids::ID_PLAY_PLAYER_INFO_UPDATE => {
                            if let Ok(entries) = parse_info_entries(&payload[1..]) {
                                for e in entries {
                                    if !report.tab.contains(&e.0) {
                                        report.tab.push(e.0);
                                    }
                                }
                            }
                        }
                        ids::ID_PLAY_PLAYER_INFO_REMOVE => {
                            let mut r = Reader::new(&payload[1..]);
                            if let Ok(n) = r.varint() {
                                for _ in 0..n {
                                    if let Ok(u) = r.uuid() {
                                        report.tab_removed.push(u);
                                    }
                                }
                            }
                        }
                        ids::ID_PLAY_ADD_ENTITY => {
                            let mut r = Reader::new(&payload[1..]);
                            if let Ok(id) = r.varint() {
                                report.entities.push(id);
                            }
                        }
                        ids::ID_PLAY_REMOVE_ENTITIES => {
                            let mut r = Reader::new(&payload[1..]);
                            if let Ok(n) = r.varint() {
                                for _ in 0..n {
                                    if let Ok(id) = r.varint() {
                                        report.removed_entities.push(id);
                                    }
                                }
                            }
                        }
                        ids::ID_PLAY_MOVE_ENTITY_POS
                        | ids::ID_PLAY_MOVE_ENTITY_POS_ROT
                        | ids::ID_PLAY_MOVE_ENTITY_ROT
                        | ids::ID_PLAY_TELEPORT_ENTITY
                        | ids::ID_PLAY_ROTATE_HEAD => {
                            report.entity_moves += 1;
                        }
                        _ => {}
                    }
                }
                Err(FrameError::Io(io))
                    if io.kind() == ErrorKind::WouldBlock || io.kind() == ErrorKind::TimedOut =>
                {
                    if last_rx.elapsed() > idle {
                        report.stop_reason = "空闲超时".into();
                        break;
                    }
                }
                Err(e) => {
                    report.stop_reason = format!("断开：{e}");
                    break;
                }
            }
        }

        if report.stop_reason.is_empty() {
            report.stop_reason = "正常结束".into();
        }
        Ok(report)
    }
}

/// 把 NBT 组件摊平成一段可读文本（探针只做展示，不还原成 JSON）。
///
/// 26.2 的 `system_chat` 带的是 NBT 组件而不是 JSON 字符串，
/// 常见形态是 `{text:"…", color:"…"}`。
fn component_to_text(tag: &alloy_proto::nbt::Tag) -> String {
    use alloy_proto::nbt::Tag;
    match tag {
        Tag::String(s) => s.clone(),
        Tag::Compound(entries) => {
            let text = entries
                .iter()
                .find(|(k, _)| k == "text")
                .map(|(_, v)| component_to_text(v))
                .unwrap_or_default();
            let color = entries
                .iter()
                .find(|(k, _)| k == "color")
                .and_then(|(_, v)| match v {
                    Tag::String(s) => Some(s.as_str()),
                    _ => None,
                });
            match color {
                Some(c) => format!("{text} ({c})"),
                None => text,
            }
        }
        other => format!("{other:?}"),
    }
}

/// 解析 `player_info_update` 的条目，返回 `(玩家名, UUID)`。
///
/// 只关心 `ADD_PLAYER`（0x01）这一位；其余位按已知长度跳过。
/// 解析失败就返回 Err —— 探针只做统计，不该因为一个字段错位就 panic。
fn parse_info_entries(body: &[u8]) -> Result<Vec<(String, Uuid)>, String> {
    let mut r = Reader::new(body);
    let actions = r.u8().map_err(|e| e.to_string())?;
    let count = r.varint().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for _ in 0..count {
        let uuid = r.uuid().map_err(|e| e.to_string())?;
        let mut name = String::new();
        if actions & 0x01 != 0 {
            name = r.string(16).map_err(|e| e.to_string())?;
            let props = r.varint().map_err(|e| e.to_string())?;
            for _ in 0..props {
                let _ = r.string(32767).map_err(|e| e.to_string())?;
                let _ = r.string(32767).map_err(|e| e.to_string())?;
                let _ = r.bool().map_err(|e| e.to_string())?;
            }
        }
        if actions & 0x02 != 0 {
            // INITIALIZE_CHAT：Optional<RemoteChatSession.Data>
            if r.bool().map_err(|e| e.to_string())? {
                return Err("探针不支持解析带聊天会话的 player_info".into());
            }
        }
        if actions & 0x04 != 0 {
            let _ = r.varint().map_err(|e| e.to_string())?;
        }
        if actions & 0x08 != 0 {
            let _ = r.bool().map_err(|e| e.to_string())?;
        }
        if actions & 0x10 != 0 {
            let _ = r.varint().map_err(|e| e.to_string())?;
        }
        if actions & 0x20 != 0 {
            // Optional<Component>：探针不解析 NBT，只要求它是空
            if r.bool().map_err(|e| e.to_string())? {
                return Err("探针不支持解析带 displayName 的 player_info".into());
            }
        }
        if actions & 0x40 != 0 {
            let _ = r.varint().map_err(|e| e.to_string())?;
        }
        if actions & 0x80 != 0 {
            let _ = r.bool().map_err(|e| e.to_string())?;
        }
        out.push((name, uuid));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captured_frame_name_lookup() {
        let f = CapturedFrame {
            stage: Stage::Login,
            flow: Flow::Clientbound,
            id: 2,
            payload: vec![0x02],
        };
        assert_eq!(f.name(), "clientbound_login_finished");
    }

    #[test]
    fn dump_index_header_matches_capture_format() {
        let mut log = FrameLog::new();
        log.push(Stage::Login, Flow::Clientbound, 3, vec![3, 0x80, 0x02]);
        let idx = log.dump_index();
        let mut lines = idx.lines();
        assert_eq!(lines.next().unwrap(), "seq\tphase\tdir\tid\tlen\toffset");
        assert_eq!(lines.next().unwrap(), "0\tlogin\ts2c\t3\t3\t0");
    }

    #[test]
    fn dump_index_offsets_accumulate() {
        let mut log = FrameLog::new();
        log.push(Stage::Login, Flow::Clientbound, 3, vec![0; 3]);
        log.push(Stage::Login, Flow::Clientbound, 2, vec![0; 45]);
        let idx = log.dump_index();
        let rows: Vec<&str> = idx.lines().skip(1).collect();
        assert!(rows[0].ends_with("\t0"));
        assert!(rows[1].ends_with("\t3"));
    }

    #[test]
    fn dump_frames_concatenates_payloads() {
        let mut log = FrameLog::new();
        log.push(Stage::Login, Flow::Clientbound, 3, vec![1, 2]);
        log.push(Stage::Login, Flow::Clientbound, 2, vec![3]);
        assert_eq!(log.dump_frames(), vec![1, 2, 3]);
    }

    #[test]
    fn counting_helpers() {
        let mut log = FrameLog::new();
        log.push(Stage::Configuration, Flow::Clientbound, 7, vec![7]);
        log.push(Stage::Configuration, Flow::Clientbound, 7, vec![7]);
        log.push(Stage::Configuration, Flow::Clientbound, 13, vec![13]);
        assert_eq!(log.count_in_stage(Stage::Configuration), 3);
        assert_eq!(log.count_id(Stage::Configuration, 7), 2);
        assert_eq!(log.len(), 3);
        assert!(!log.is_empty());
    }
}
