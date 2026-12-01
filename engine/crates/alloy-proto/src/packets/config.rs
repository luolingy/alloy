//! Configuration 阶段（1.20.2+）：注册表、标签、已知数据包协商。

use crate::ids::{
    ID_CFG_CUSTOM_PAYLOAD, ID_CFG_DISCONNECT, ID_CFG_FINISH_CONFIGURATION, ID_CFG_KEEP_ALIVE,
    ID_CFG_PING, ID_CFG_REGISTRY_DATA, ID_CFG_SELECT_KNOWN_PACKS, ID_CFG_UPDATE_ENABLED_FEATURES,
    ID_SB_CFG_CLIENT_INFORMATION, ID_SB_CFG_FINISH_CONFIGURATION, ID_SB_CFG_KEEP_ALIVE,
    ID_SB_CFG_PONG, ID_SB_CFG_SELECT_KNOWN_PACKS,
};
use crate::reader::{ProtoError, Reader, Result};
use crate::writer::Writer;

/// 客户端信息（serverbound，配置阶段 0x00，游戏阶段 0x0E 同构）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInformation {
    pub language: String,
    pub view_distance: i8,
    /// 0=完整 1=仅命令 2=隐藏
    pub chat_visibility: i32,
    pub chat_colors: bool,
    pub model_customisation: u8,
    /// 0=左手 1=右手
    pub main_hand: i32,
    pub text_filtering_enabled: bool,
    pub allows_listing: bool,
    /// 0=全部 1=减少 2=最少
    pub particle_status: i32,
}

impl Default for ClientInformation {
    fn default() -> Self {
        ClientInformation {
            language: "zh_cn".into(),
            view_distance: 8,
            chat_visibility: 0,
            chat_colors: true,
            model_customisation: 0,
            main_hand: 1,
            text_filtering_enabled: false,
            allows_listing: true,
            particle_status: 0,
        }
    }
}

impl ClientInformation {
    pub fn write(&self, w: &mut Writer) {
        w.string(&self.language);
        w.i8(self.view_distance);
        w.varint(self.chat_visibility);
        w.bool(self.chat_colors);
        w.u8(self.model_customisation);
        w.varint(self.main_hand);
        w.bool(self.text_filtering_enabled);
        w.bool(self.allows_listing);
        w.varint(self.particle_status);
    }

    pub fn read(r: &mut Reader<'_>) -> Result<Self> {
        Ok(ClientInformation {
            language: r.string(16)?,
            view_distance: r.i8()?,
            chat_visibility: r.varint()?,
            chat_colors: r.bool()?,
            model_customisation: r.u8()?,
            main_hand: r.varint()?,
            text_filtering_enabled: r.bool()?,
            allows_listing: r.bool()?,
            particle_status: r.varint()?,
        })
    }
}

/// `clientbound/custom_payload`（0x01）：Identifier 通道 + 余下字节。
pub fn write_custom_payload(w: &mut Writer, channel: &str, data: &[u8]) {
    w.varint(ID_CFG_CUSTOM_PAYLOAD);
    w.string(channel);
    w.bytes(data);
}

/// `clientbound/disconnect`（0x02）：JSON 文本组件。
pub fn write_disconnect(w: &mut Writer, json: &str) {
    w.varint(ID_CFG_DISCONNECT);
    w.string(json);
}

/// `clientbound/finish_configuration`（0x03）：空包。
pub fn write_finish_configuration(w: &mut Writer) {
    w.varint(ID_CFG_FINISH_CONFIGURATION);
}

/// `clientbound/keep_alive`（0x04）：i64。
pub fn write_keep_alive(w: &mut Writer, id: i64) {
    w.varint(ID_CFG_KEEP_ALIVE);
    w.i64(id);
}

/// `clientbound/ping`（0x05）：i32。
pub fn write_ping(w: &mut Writer, id: i32) {
    w.varint(ID_CFG_PING);
    w.i32(id);
}

/// `clientbound/registry_data`（0x07）：Identifier 注册表名 + 条目列表。
///
/// 每个条目 = Identifier + Optional<TAG>。这里不做结构校验，交给上层。
pub fn write_registry_data_header(w: &mut Writer, registry: &str, entry_count: i32) {
    w.varint(ID_CFG_REGISTRY_DATA);
    w.string(registry);
    w.varint(entry_count);
}

/// `clientbound/update_enabled_features`（0x0C）：Identifier 列表。
pub fn write_update_enabled_features(w: &mut Writer, features: &[&str]) {
    w.varint(ID_CFG_UPDATE_ENABLED_FEATURES);
    w.varint(features.len() as i32);
    for f in features {
        w.string(f);
    }
}

/// `clientbound/select_known_packs`（0x0E）：每个 = namespace + id + version。
pub fn write_select_known_packs(w: &mut Writer, packs: &[(&str, &str, &str)]) {
    w.varint(ID_CFG_SELECT_KNOWN_PACKS);
    w.varint(packs.len() as i32);
    for (ns, id, ver) in packs {
        w.string(ns);
        w.string(id);
        w.string(ver);
    }
}

// ---------------- serverbound ----------------

/// `serverbound/client_information`（0x00）。
pub fn write_client_information(w: &mut Writer, info: &ClientInformation) {
    w.varint(ID_SB_CFG_CLIENT_INFORMATION);
    info.write(w);
}

/// `serverbound/select_known_packs`（0x07）。
pub fn write_sb_select_known_packs(w: &mut Writer, packs: &[(&str, &str, &str)]) {
    w.varint(ID_SB_CFG_SELECT_KNOWN_PACKS);
    w.varint(packs.len() as i32);
    for (ns, id, ver) in packs {
        w.string(ns);
        w.string(id);
        w.string(ver);
    }
}

/// `serverbound/finish_configuration`（0x03）。
pub fn write_sb_finish_configuration(w: &mut Writer) {
    w.varint(ID_SB_CFG_FINISH_CONFIGURATION);
}

/// `serverbound/keep_alive`（0x04）。
pub fn write_sb_keep_alive(w: &mut Writer, id: i64) {
    w.varint(ID_SB_CFG_KEEP_ALIVE);
    w.i64(id);
}

/// `serverbound/pong`（0x05）。
pub fn write_sb_pong(w: &mut Writer, id: i32) {
    w.varint(ID_SB_CFG_PONG);
    w.i32(id);
}

/// 解析 `serverbound/client_information`。
pub fn read_client_information(body: &[u8]) -> Result<ClientInformation> {
    let mut r = Reader::new(body);
    if r.varint()? != ID_SB_CFG_CLIENT_INFORMATION {
        return Err(ProtoError::Malformed("不是 serverbound/client_information"));
    }
    ClientInformation::read(&mut r)
}

/// 解析 `serverbound/select_known_packs`，返回 (namespace, id, version) 列表。
pub fn read_select_known_packs(body: &[u8]) -> Result<Vec<(String, String, String)>> {
    let mut r = Reader::new(body);
    if r.varint()? != ID_SB_CFG_SELECT_KNOWN_PACKS {
        return Err(ProtoError::Malformed("不是 serverbound/select_known_packs"));
    }
    let n = r.varint()?;
    if n < 0 || n > 64 {
        return Err(ProtoError::Malformed("known packs 数量异常"));
    }
    let mut out = Vec::with_capacity(n as usize);
    for _ in 0..n {
        out.push((r.string(32767)?, r.string(32767)?, r.string(32767)?));
    }
    Ok(out)
}

/// 解析 `serverbound/keep_alive`，返回 id。
pub fn read_keep_alive(body: &[u8], expected_id: i32) -> Result<i64> {
    let mut r = Reader::new(body);
    if r.varint()? != expected_id {
        return Err(ProtoError::Malformed("keep_alive id 不匹配"));
    }
    r.i64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finish_configuration_is_one_byte() {
        let mut w = Writer::new();
        write_finish_configuration(&mut w);
        assert_eq!(w.as_slice(), &[0x03]);
    }

    #[test]
    fn client_information_roundtrip() {
        let info = ClientInformation::default();
        let mut w = Writer::new();
        write_client_information(&mut w, &info);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_SB_CFG_CLIENT_INFORMATION);
        assert_eq!(read_client_information(&bytes).unwrap(), info);
    }

    #[test]
    fn select_known_packs_roundtrip() {
        let packs = [("minecraft", "core", "26.2"), ("minecraft", "simulation", "26.2")];
        let mut w = Writer::new();
        write_select_known_packs(&mut w, &packs);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_CFG_SELECT_KNOWN_PACKS);
        assert_eq!(bytes[1], 2);
        // 长度自检：每个 pack = 3 个字符串
        assert!(bytes.len() > 20);
    }

    #[test]
    fn sb_select_known_packs_zero_means_no_packs() {
        // 探针故意回 0，逼服务端下发全量注册表
        let mut w = Writer::new();
        write_sb_select_known_packs(&mut w, &[]);
        assert_eq!(w.as_slice(), &[0x07, 0x00]);
        assert_eq!(read_select_known_packs(w.as_slice()).unwrap().len(), 0);
    }

    #[test]
    fn keep_alive_roundtrip_and_id_check() {
        let mut w = Writer::new();
        write_sb_keep_alive(&mut w, -12345);
        let bytes = w.into_vec();
        assert_eq!(read_keep_alive(&bytes, ID_SB_CFG_KEEP_ALIVE).unwrap(), -12345);
        assert!(read_keep_alive(&bytes, ID_SB_CFG_PONG).is_err());
    }

    #[test]
    fn custom_payload_has_channel_prefix() {
        let mut w = Writer::new();
        write_custom_payload(&mut w, "minecraft:brand", b"\x05Alloy");
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, ID_CFG_CUSTOM_PAYLOAD);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.string(32767).unwrap(), "minecraft:brand");
        assert_eq!(r.remaining(), 6);
    }

    #[test]
    fn registry_data_header_layout() {
        let mut w = Writer::new();
        write_registry_data_header(&mut w, "minecraft:dimension_type", 4);
        let bytes = w.into_vec();
        assert_eq!(bytes[0] as i32, 0x07);
        let mut r = Reader::new(&bytes[1..]);
        assert_eq!(r.string(32767).unwrap(), "minecraft:dimension_type");
        assert_eq!(r.varint().unwrap(), 4);
    }
}
