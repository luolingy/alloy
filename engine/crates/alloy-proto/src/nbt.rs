//! 最小 NBT 编码器 —— 只够写聊天/断开原因用的文本组件。
//!
//! 26.2 的 `Component` 在线上**不是** JSON 字符串，而是 NBT
//! （`ComponentSerialization.STREAM_CODEC` 走 `FriendlyByteBuf.writeNbt`）。
//! 写成 JSON 字符串的话客户端读第一个字节当 tag id，直接报
//! `Invalid tag id: 72`（72 = `{` 后面的长度字节）。
//!
//! 网络 NBT 的格式（1.20.2+ 去掉了根名字）：
//! ```text
//! [1B tag id][payload]        // tag id 0 表示 null，后面什么都没有
//! ```
//! compound 的 payload 是若干 `[1B tag id][UTF 名字][payload]`，最后跟一个 0。
//! 这里的 UTF 是 **u16 长度 + 字节**，不是协议字符串的 VarInt 长度。

use crate::writer::Writer;

/// NBT 标签。只实现组件用得上的几种。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tag {
    /// TAG_End（只在 compound 结尾出现，正常不该被单独持有）。
    End,
    Byte(i8),
    Int(i32),
    String(String),
    /// TAG_List：元素类型 + 数量 + 元素。
    List(Vec<Tag>),
    Compound(Vec<(String, Tag)>),
}

impl Tag {
    pub fn compound(entries: Vec<(impl Into<String>, Tag)>) -> Tag {
        Tag::Compound(entries.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    pub fn str(s: impl Into<String>) -> Tag {
        Tag::String(s.into())
    }

    fn type_id(&self) -> u8 {
        match self {
            Tag::End => 0,
            Tag::Byte(_) => 1,
            Tag::Int(_) => 3,
            Tag::String(_) => 8,
            Tag::List(_) => 9,
            Tag::Compound(_) => 10,
        }
    }

    /// 写 payload（不含 tag id）。
    fn write_payload(&self, w: &mut Writer) {
        match self {
            Tag::End => {}
            Tag::Byte(v) => {
                w.i8(*v);
            }
            Tag::Int(v) => {
                w.i32(*v);
            }
            Tag::String(s) => write_nbt_string(w, s),
            Tag::List(items) => {
                let elem = items.first().map_or(0, |t| t.type_id());
                w.u8(elem);
                w.i32(items.len() as i32);
                for it in items {
                    it.write_payload(w);
                }
            }
            Tag::Compound(entries) => {
                for (k, v) in entries {
                    w.u8(v.type_id());
                    write_nbt_string(w, k);
                    v.write_payload(w);
                }
                w.u8(0); // TAG_End
            }
        }
    }
}

/// NBT 的字符串是 u16 长度 + UTF-8 字节（不是 VarInt）。
fn write_nbt_string(w: &mut Writer, s: &str) {
    let bytes = s.as_bytes();
    debug_assert!(bytes.len() <= u16::MAX as usize, "NBT 字符串过长：{}", bytes.len());
    w.u16(bytes.len() as u16);
    w.bytes(bytes);
}

/// 按 `FriendlyByteBuf.writeNbt` 的格式写一个根标签。
pub fn write_network_nbt(w: &mut Writer, tag: &Tag) {
    w.u8(tag.type_id());
    if tag.type_id() != 0 {
        tag.write_payload(w);
    }
}

/// 读一个网络 NBT 根标签（`FriendlyByteBuf.readNbt` 的格式）。
///
/// 只认组件会用到的几种 tag，遇到别的（long/float/byte_array…）返回错误，
/// 不认识的类型不猜长度，免得越界。
pub fn read_network_nbt(r: &mut crate::reader::Reader<'_>) -> crate::Result<Tag> {
    let id = r.u8()?;
    if id == 0 {
        return Ok(Tag::End);
    }
    read_payload(r, id)
}

fn read_payload(r: &mut crate::reader::Reader<'_>, id: u8) -> crate::Result<Tag> {
    Ok(match id {
        1 => Tag::Byte(r.i8()?),
        3 => Tag::Int(r.i32()?),
        8 => Tag::String(read_nbt_string(r)?),
        9 => {
            let elem = r.u8()?;
            let n = r.i32()?;
            if n < 0 {
                return Err(crate::ProtoError::Malformed("NBT 列表长度为负"));
            }
            let mut items = Vec::with_capacity(n.min(64) as usize);
            for _ in 0..n {
                items.push(read_payload(r, elem)?);
            }
            Tag::List(items)
        }
        10 => {
            let mut entries = Vec::new();
            loop {
                let t = r.u8()?;
                if t == 0 {
                    break;
                }
                let key = read_nbt_string(r)?;
                entries.push((key, read_payload(r, t)?));
            }
            Tag::Compound(entries)
        }
        _ => return Err(crate::ProtoError::Malformed("不支持的 NBT tag id")),
    })
}

fn read_nbt_string(r: &mut crate::reader::Reader<'_>) -> crate::Result<String> {
    let n = r.u16()? as usize;
    let bytes = r.bytes(n)?;
    String::from_utf8(bytes.to_vec()).map_err(|_| crate::ProtoError::InvalidUtf8)
}

/// 纯文本组件：`{"text": "..."}`，可选颜色。
pub fn text_component(text: &str, color: Option<&str>) -> Tag {
    let mut entries = vec![("text".to_string(), Tag::str(text))];
    if let Some(c) = color {
        entries.push(("color".to_string(), Tag::str(c)));
    }
    Tag::Compound(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_component_matches_vanilla_bytes() {
        let mut w = Writer::new();
        write_network_nbt(&mut w, &text_component("hi", None));
        // 0A(compound) | 08(string) 00 04 "text" 00 02 "hi" | 00(end)
        assert_eq!(
            w.as_slice(),
            &[0x0a, 0x08, 0x00, 0x04, b't', b'e', b'x', b't', 0x00, 0x02, b'h', b'i', 0x00]
        );
    }

    #[test]
    fn colored_component_has_two_string_entries() {
        let mut w = Writer::new();
        write_network_nbt(&mut w, &text_component("x", Some("aqua")));
        let bytes = w.as_slice();
        assert_eq!(bytes[0], 0x0a);
        assert_eq!(*bytes.last().unwrap(), 0x00);
        // 两处 08 开头：text 与 color
        assert_eq!(bytes.iter().filter(|b| **b == 0x08).count(), 2);
        assert!(bytes.windows(7).any(|s| s == b"\x00\x05color"));
    }

    #[test]
    fn empty_string_is_zero_length() {
        let mut w = Writer::new();
        write_network_nbt(&mut w, &text_component("", None));
        assert_eq!(
            w.as_slice(),
            &[0x0a, 0x08, 0x00, 0x04, b't', b'e', b'x', b't', 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn roundtrip_through_the_reader() {
        use crate::reader::Reader;
        let tag = text_component("你好 <a>", Some("gold"));
        let mut w = Writer::new();
        write_network_nbt(&mut w, &tag);
        let bytes = w.into_vec();
        let mut r = Reader::new(&bytes);
        assert_eq!(read_network_nbt(&mut r).unwrap(), tag);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn reader_rejects_unknown_tag() {
        use crate::reader::Reader;
        let mut r = Reader::new(&[0x07]);
        assert!(read_network_nbt(&mut r).is_err());
    }

    #[test]
    fn string_length_is_u16_not_varint() {        // 200 字节的文本：u16 长度是 0x00C8；误写成 VarInt 会是 0xC8 0x01。
        let long = "a".repeat(200);
        let mut w = Writer::new();
        write_network_nbt(&mut w, &text_component(&long, None));
        let bytes = w.as_slice();
        // 0A | 08 | 0004 "text" | u16 长度 | 200 字节 | 00
        let len_at = 1 + 1 + 2 + 4;
        assert_eq!(&bytes[len_at..len_at + 2], &[0x00, 0xc8], "u16 高位在前");
        assert_eq!(bytes.len(), len_at + 2 + 200 + 1);
    }
}
