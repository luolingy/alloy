//! 连接：把帧层包成一个可读写的「包通道」，并记录协议阶段与压缩状态。

use std::io::{Read, Write};

use alloy_proto::{Flow, Stage};

use crate::frame::{self, FrameError, Result};

/// 一条已建立的连接。
pub struct Connection<S> {
    stream: S,
    /// `None` = 未协商压缩。
    compression: Option<u32>,
    stage: Stage,
    /// 对端描述（日志用）。
    peer: String,
}

impl<S: Read + Write> Connection<S> {
    pub fn new(stream: S, peer: impl Into<String>) -> Self {
        Connection {
            stream,
            compression: None,
            stage: Stage::Handshake,
            peer: peer.into(),
        }
    }

    pub fn peer(&self) -> &str {
        &self.peer
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn set_stage(&mut self, stage: Stage) {
        self.stage = stage;
    }

    pub fn compression(&self) -> Option<u32> {
        self.compression
    }

    /// 开启压缩。调用方必须**先**把 `Set Compression` 包写出去再调这里。
    pub fn enable_compression(&mut self, threshold: u32) {
        self.compression = Some(threshold);
    }

    /// 读一个包体（已解压、去长度前缀）。
    pub fn read_packet(&mut self) -> Result<Vec<u8>> {
        let body = frame::read_frame(&mut self.stream, self.compression)?;
        if trace_enabled() {
            eprintln!(
                "[trace] <- {} len={}",
                describe_packet(self.stage, Flow::Serverbound, &body),
                body.len()
            );
        }
        Ok(body)
    }

    /// 写一个包体。
    pub fn write_packet(&mut self, payload: &[u8]) -> Result<()> {
        if trace_enabled() {
            eprintln!(
                "[trace] -> {} len={}",
                describe_packet(self.stage, Flow::Clientbound, payload),
                payload.len()
            );
        }
        frame::write_frame(&mut self.stream, payload, self.compression)
    }

    /// 拿底层流（JNI/测试用）。
    pub fn stream(&self) -> &S {
        &self.stream
    }

    pub fn stream_mut(&mut self) -> &mut S {
        &mut self.stream
    }
}

/// 是否打印逐包追踪（`ALLOY_TRACE=1` 时开启，排查线上字节问题时用）。
fn trace_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("ALLOY_TRACE").is_ok_and(|v| v == "1"))
}

/// 包名（日志用）：把 id 翻译成 `阶段/方向:名字`。
pub fn describe_packet(stage: Stage, flow: Flow, body: &[u8]) -> String {
    if body.is_empty() {
        return format!("{stage:?}/{flow:?}:<空>");
    }
    let mut cur = std::io::Cursor::new(body);
    match frame::read_varint(&mut cur) {
        Ok(id) => match alloy_proto::generated_packets::name_of(stage, flow, id) {
            Some(name) => format!("{stage:?}/{flow:?}:0x{id:02x} {name}"),
            None => format!("{stage:?}/{flow:?}:0x{id:02x} <未知>"),
        },
        Err(_) => format!("{stage:?}/{flow:?}:<无法读 id>"),
    }
}

/// 把 `FrameError` 转成便于日志的一句话。
pub fn describe_error(e: &FrameError) -> String {
    match e {
        FrameError::Io(io) if io.kind() == std::io::ErrorKind::UnexpectedEof => "对端关闭连接".into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn stage_transitions_are_recorded() {
        let mut c = Connection::new(Cursor::new(Vec::<u8>::new()), "test");
        assert_eq!(c.stage(), Stage::Handshake);
        c.set_stage(Stage::Login);
        assert_eq!(c.stage(), Stage::Login);
    }

    #[test]
    fn compression_starts_disabled() {
        let c = Connection::new(Cursor::new(Vec::<u8>::new()), "test");
        assert_eq!(c.compression(), None);
    }

    #[test]
    fn write_then_read_through_same_buffer() {
        let mut buf = Vec::new();
        {
            let mut c = Connection::new(Cursor::new(&mut buf), "test");
            c.write_packet(&[0x01, 0x02, 0x03]).unwrap();
            c.write_packet(&[0x04]).unwrap();
        }
        let mut cur = Cursor::new(buf);
        let mut c = Connection::new(&mut cur, "test");
        assert_eq!(c.read_packet().unwrap(), vec![0x01, 0x02, 0x03]);
        assert_eq!(c.read_packet().unwrap(), vec![0x04]);
    }

    #[test]
    fn compression_applies_to_subsequent_packets_only() {
        let mut buf = Vec::new();
        {
            let mut c = Connection::new(Cursor::new(&mut buf), "test");
            // Set Compression 自己走未压缩帧
            c.write_packet(&[0x03, 0x80, 0x02]).unwrap();
            c.enable_compression(256);
            c.write_packet(&[0x02; 400]).unwrap();
        }
        // 第一帧未压缩：长度 3 + 3 字节
        assert_eq!(buf[0], 3);
        assert_eq!(&buf[1..4], &[0x03, 0x80, 0x02]);

        let mut cur = Cursor::new(buf);
        let mut c = Connection::new(&mut cur, "test");
        assert_eq!(c.read_packet().unwrap(), vec![0x03, 0x80, 0x02]);
        c.enable_compression(256);
        assert_eq!(c.read_packet().unwrap(), vec![0x02; 400]);
    }

    #[test]
    fn describe_packet_resolves_names() {
        let s = describe_packet(Stage::Login, Flow::Clientbound, &[0x02, 0x00]);
        assert!(s.contains("clientbound_login_finished"), "实际: {s}");

        let s = describe_packet(Stage::Play, Flow::Clientbound, &[0x2D]);
        assert!(s.contains("clientbound_level_chunk_with_light"), "实际: {s}");
    }

    #[test]
    fn describe_packet_handles_empty_and_unknown() {
        assert!(describe_packet(Stage::Play, Flow::Clientbound, &[]).contains("空"));
        // 141 不在 play clientbound 表里（最大 140），用两字节 VarInt 表示
        let s = describe_packet(Stage::Play, Flow::Clientbound, &[0x8D, 0x01]);
        assert!(s.contains("未知"), "实际: {s}");
    }
}
