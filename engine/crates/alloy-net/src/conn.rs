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
    /// 已从 socket 读进来、但还没凑成一个完整帧的字节。
    ///
    /// 服务端用 50ms 读超时轮询收件箱，`read` 随时可能在帧中间返回
    /// `WouldBlock`。这些字节必须先攒着，否则超时一次就丢半帧。
    read_buf: Vec<u8>,
}

impl<S: Read + Write> Connection<S> {
    pub fn new(stream: S, peer: impl Into<String>) -> Self {
        Connection {
            stream,
            compression: None,
            stage: Stage::Handshake,
            peer: peer.into(),
            read_buf: Vec::new(),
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
    ///
    /// 读超时时返回 `FrameError::Io(WouldBlock/TimedOut)`，但**已经读到的字节
    /// 留在内部缓冲里**，下次调用接着拼帧，不会丢数据。
    pub fn read_packet(&mut self) -> Result<Vec<u8>> {
        loop {
            if let Some(body) = frame::take_frame(&mut self.read_buf, self.compression)? {
                if trace_enabled() {
                    eprintln!(
                        "[trace] <- {} len={}",
                        describe_packet(self.stage, Flow::Serverbound, &body),
                        body.len()
                    );
                }
                return Ok(body);
            }
            let mut chunk = [0u8; 16 * 1024];
            match self.stream.read(&mut chunk) {
                Ok(0) => {
                    return Err(FrameError::Io(std::io::Error::from(
                        std::io::ErrorKind::UnexpectedEof,
                    )))
                }
                Ok(n) => self.read_buf.extend_from_slice(&chunk[..n]),
                Err(e) => return Err(FrameError::Io(e)),
            }
        }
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

    /// 一次给一小段数据，下一次就超时 —— 模拟服务端的 50ms 读超时。
    struct Trickle {
        data: Vec<u8>,
        pos: usize,
        step: usize,
        next_blocks: bool,
    }

    impl Read for Trickle {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.next_blocks {
                self.next_blocks = false;
                return Err(std::io::Error::from(std::io::ErrorKind::WouldBlock));
            }
            self.next_blocks = true;
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            let n = self.step.min(self.data.len() - self.pos).min(out.len());
            out[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    impl Write for Trickle {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn timeout_in_the_middle_of_a_frame_keeps_the_bytes() {
        let payload = vec![0x2Au8; 300];
        let mut wire = Vec::new();
        frame::write_frame(&mut wire, &payload, None).unwrap();

        let mut c = Connection::new(
            Trickle {
                data: wire,
                pos: 0,
                step: 17,
                next_blocks: false,
            },
            "test",
        );

        let mut timeouts = 0;
        loop {
            match c.read_packet() {
                Ok(body) => {
                    assert_eq!(body, payload, "拼出来的包必须完整");
                    break;
                }
                Err(FrameError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock =>
                {
                    timeouts += 1;
                    assert!(timeouts < 500, "不该一直超时");
                }
                Err(e) => panic!("意外错误: {e}"),
            }
        }
        assert!(timeouts > 0, "这个用例必须至少超时一次，否则没测到点子上");
    }

    #[test]
    fn take_frame_does_not_consume_a_partial_frame() {
        let payload = b"hello".to_vec();
        let mut wire = Vec::new();
        frame::write_frame(&mut wire, &payload, None).unwrap();

        // 只给前 3 字节：应该返回 None，而且缓冲区一个字节都不能少
        let mut buf = wire[..3].to_vec();
        assert!(frame::take_frame(&mut buf, None).unwrap().is_none());
        assert_eq!(buf, wire[..3], "半帧不能被消费");

        // 补全后能取出来
        buf.extend_from_slice(&wire[3..]);
        assert_eq!(frame::take_frame(&mut buf, None).unwrap().unwrap(), payload);
        assert!(buf.is_empty(), "取完帧后缓冲应该清空");
    }
}
