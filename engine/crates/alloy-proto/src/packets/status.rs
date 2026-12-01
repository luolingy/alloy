//! Status（多人列表 ping）阶段。

use crate::ids::{ID_STATUS_PONG, ID_STATUS_RESPONSE};
use crate::writer::Writer;

/// 构造状态响应 JSON。
///
/// 字段顺序无所谓（客户端按名取值），但 `version.protocol` 必须是 **776**，
/// 否则客户端会显示「版本不兼容」。
pub fn status_json(version_name: &str, protocol: i32, max_players: i32, online: i32, motd: &str) -> String {
    format!(
        r#"{{"version":{{"name":"{version_name}","protocol":{protocol}}},"players":{{"max":{max_players},"online":{online},"sample":[]}},"description":{{"text":"{motd}"}}}}"#
    )
}

/// `clientbound/status_response`（0x00）：VarInt id + 字符串 JSON。
pub fn write_status_response(w: &mut Writer, json: &str) {
    w.varint(ID_STATUS_RESPONSE);
    w.string(json);
}

/// `clientbound/pong_response`（0x01）：VarInt id + i64（原样回显客户端的 payload）。
pub fn write_pong(w: &mut Writer, payload: i64) {
    w.varint(ID_STATUS_PONG);
    w.i64(payload);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reader;

    #[test]
    fn status_json_is_valid_shape() {
        let json = status_json("26.2", 776, 20, 0, "Alloy");
        assert!(json.contains(r#""protocol":776"#));
        assert!(json.contains(r#""max":20"#));
        assert!(json.contains(r#""text":"Alloy""#));
        // 简单括号配平检查
        assert_eq!(json.matches('{').count(), json.matches('}').count());
    }

    #[test]
    fn status_response_encoding() {
        let mut w = Writer::new();
        write_status_response(&mut w, "{}");
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, 0x00);
        assert_eq!(bytes[1], 2); // 长度前缀
        assert_eq!(&bytes[2..], b"{}");
    }

    #[test]
    fn pong_echoes_payload() {
        let mut w = Writer::new();
        write_pong(&mut w, 0x1122_3344_5566_7788);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, 0x01);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.i64().unwrap(), 0x1122_3344_5566_7788);
    }
}
