//! Login 阶段。
//!
//! ★ 这里有一个 26.2 的关键变更：`login_finished`（Login Success）在
//! `GameProfile` 之后多了 **16 字节 sessionId**。漏掉它客户端会直接报
//! `无法解码packet 'clientbound/minecraft:login_finished'`。

use alloy_core::Uuid;

use crate::ids::{
    ID_LOGIN_COMPRESSION, ID_LOGIN_DISCONNECT, ID_LOGIN_FINISHED, ID_SB_LOGIN_ACKNOWLEDGED,
    ID_SB_LOGIN_HELLO,
};
use crate::reader::{ProtoError, Reader, Result};
use crate::session::session_id;
use crate::writer::Writer;

/// `clientbound/login_disconnect`（0x00）：VarInt id + JSON 文本组件。
pub fn write_login_disconnect(w: &mut Writer, json: &str) {
    w.varint(ID_LOGIN_DISCONNECT);
    w.string(json);
}

/// `clientbound/login_compression`（0x03）：VarInt id + VarInt 阈值。
///
/// **必须在 login_finished 之前发**，且它自己还走未压缩帧。
pub fn write_set_compression(w: &mut Writer, threshold: i32) {
    w.varint(ID_LOGIN_COMPRESSION);
    w.varint(threshold);
}

/// `clientbound/login_finished`（0x02，即 Login Success）。
///
/// 线上布局（26.2）：
/// ```text
/// VarInt  packet id = 2
/// UUID    profile id
/// String  name
/// VarInt  properties 数量（我们恒为 0）
/// UUID    sessionId        ← 26.2 新增，进程级随机 v4
/// ```
///
/// 名字长度 10 时整包应为 **45 字节**（抓包实证）。
pub fn write_login_success(w: &mut Writer, uuid: &Uuid, name: &str, session_id: &Uuid) {
    w.varint(ID_LOGIN_FINISHED);
    w.uuid(uuid);
    w.string(name);
    w.varint(0); // properties 数组长度 = 0
    w.uuid(session_id);
}

/// 便捷版：session id 取进程级单例（与官方 `ServerConnectionListener` 语义一致）。
pub fn write_login_success_with_process_session(w: &mut Writer, uuid: &Uuid, name: &str) {
    let sid = session_id();
    write_login_success(w, uuid, name, &sid);
}

/// `serverbound/hello`（0x00）：VarInt id + name + profile UUID。
pub fn write_hello(w: &mut Writer, name: &str, profile: &Uuid) {
    w.varint(ID_SB_LOGIN_HELLO);
    w.string(name);
    w.uuid(profile);
}

/// `serverbound/login_acknowledged`（0x03）：空包。
pub fn write_login_acknowledged(w: &mut Writer) {
    w.varint(ID_SB_LOGIN_ACKNOWLEDGED);
}

/// 解析 `serverbound/hello`。
pub fn read_hello(body: &[u8]) -> Result<(String, Uuid)> {
    let mut r = Reader::new(body);
    let id = r.varint()?;
    if id != ID_SB_LOGIN_HELLO {
        return Err(ProtoError::Malformed("不是 serverbound/hello"));
    }
    let name = r.string(16)?;
    let uuid = r.uuid()?;
    Ok((name, uuid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::Reader;

    fn alloy_probe_uuid() -> Uuid {
        // 抓包里官方服务端给 AlloyProbe 下发的离线 UUID
        Uuid::from_bytes([
            0x8d, 0x45, 0x95, 0xd6, 0xa6, 0xda, 0x36, 0x52, 0xbb, 0x70, 0xe8, 0xb8, 0x62, 0xd6,
            0xde, 0x7e,
        ])
    }

    #[test]
    fn login_success_is_45_bytes_for_10_char_name() {
        let sid = Uuid::random_v4();
        let mut w = Writer::new();
        write_login_success(&mut w, &alloy_probe_uuid(), "AlloyProbe", &sid);
        assert_eq!(
            w.len(),
            45,
            "名字长度 10 时 login_finished 必须是 45 字节（抓包实证）"
        );
    }

    #[test]
    fn login_success_layout_matches_capture_prefix() {
        let sid = Uuid::from_bytes([0x1f, 0xed, 0x57, 0x6e, 0x9b, 0x1e, 0x45, 0x89, 0x84, 0x91, 0x69, 0x9a, 0xda, 0xbc, 0xf5, 0x13]);
        let mut w = Writer::new();
        write_login_success(&mut w, &alloy_probe_uuid(), "AlloyProbe", &sid);
        let bytes = w.into_vec();

        // 抓包前 19 字节：02 8d45...d67e 0a "AlloyProbe"
        assert_eq!(bytes[0] as i32, 0x02);
        assert_eq!(&bytes[1..17], alloy_probe_uuid().as_bytes());
        assert_eq!(bytes[17], 0x0a); // 名字长度
        assert_eq!(&bytes[18..28], b"AlloyProbe");
        assert_eq!(bytes[28], 0x00); // properties 数量
        assert_eq!(&bytes[29..45], sid.as_bytes(), "末尾 16 字节必须是 sessionId");
    }

    #[test]
    fn login_success_tail_is_session_id_uuid_v4() {
        let mut w = Writer::new();
        write_login_success_with_process_session(&mut w, &alloy_probe_uuid(), "x");
        let bytes = w.into_vec();
        let tail: [u8; 16] = bytes[bytes.len() - 16..].try_into().unwrap();
        let sid = Uuid::from_bytes(tail);
        assert_eq!(sid.version(), 4, "session id 应为 v4 随机 UUID");
    }

    #[test]
    fn set_compression_is_3_bytes_for_256() {
        let mut w = Writer::new();
        write_set_compression(&mut w, 256);
        assert_eq!(w.as_slice(), &[0x03, 0x80, 0x02], "抓包实测 Set Compression(256) = 03 80 02");
    }

    #[test]
    fn login_disconnect_is_json_string() {
        let mut w = Writer::new();
        write_login_disconnect(&mut w, r#"{"text":"bye"}"#);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, 0x00);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.string(32767).unwrap(), r#"{"text":"bye"}"#);
    }

    #[test]
    fn hello_roundtrip() {
        let mut w = Writer::new();
        write_hello(&mut w, "crhy123", &alloy_probe_uuid());
        let bytes = w.into_vec();
        let (name, uuid) = read_hello(&bytes).unwrap();
        assert_eq!(name, "crhy123");
        assert_eq!(uuid, alloy_probe_uuid());
    }

    #[test]
    fn hello_rejects_wrong_id() {
        let bytes = [0x05u8, 0x00];
        assert!(read_hello(&bytes).is_err());
    }
}
