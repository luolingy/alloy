//! 协议读取器：与 [`crate::writer::Writer`] 对称，越界/格式错误一律返回 [`ProtoError`]。

use alloy_core::{BlockPos, Uuid};

/// 解码错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoError {
    /// 数据不够（需要 n 字节，只剩 m 字节）。
    UnexpectedEof { need: usize, have: usize },
    /// VarInt/VarLong 超过 5/10 字节。
    VarIntTooLong,
    /// 字符串不是合法 UTF-8。
    InvalidUtf8,
    /// 字符串长度超过协议上限。
    StringTooLong(usize),
    /// 通用语义错误。
    Malformed(&'static str),
}

impl std::fmt::Display for ProtoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProtoError::UnexpectedEof { need, have } => {
                write!(f, "数据不足：需要 {need} 字节，只剩 {have}")
            }
            ProtoError::VarIntTooLong => write!(f, "VarInt 超过 5 字节"),
            ProtoError::InvalidUtf8 => write!(f, "字符串不是合法 UTF-8"),
            ProtoError::StringTooLong(n) => write!(f, "字符串过长：{n} 字节"),
            ProtoError::Malformed(m) => write!(f, "格式错误：{m}"),
        }
    }
}

impl std::error::Error for ProtoError {}

pub type Result<T> = std::result::Result<T, ProtoError>;

/// 游标式读取器。
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n {
            return Err(ProtoError::UnexpectedEof {
                need: n,
                have: self.remaining(),
            });
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }

    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }

    pub fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }

    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        self.take(n)
    }

    /// 读 VarInt（最多 5 字节）。
    pub fn varint(&mut self) -> Result<i32> {
        let mut value: u32 = 0;
        for i in 0..5 {
            let b = self.u8()?;
            value |= ((b & 0x7F) as u32) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(value as i32);
            }
        }
        Err(ProtoError::VarIntTooLong)
    }

    /// 读 VarLong（最多 10 字节）。
    pub fn varlong(&mut self) -> Result<i64> {
        let mut value: u64 = 0;
        for i in 0..10 {
            let b = self.u8()?;
            value |= ((b & 0x7F) as u64) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(value as i64);
            }
        }
        Err(ProtoError::VarIntTooLong)
    }

    /// 读字符串：VarInt 长度 + UTF-8。
    pub fn string(&mut self, max_len: usize) -> Result<String> {
        let len = self.varint()?;
        if len < 0 {
            return Err(ProtoError::Malformed("字符串长度为负"));
        }
        let len = len as usize;
        if len > max_len * 4 {
            return Err(ProtoError::StringTooLong(len));
        }
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes)
            .map(|s| s.to_string())
            .map_err(|_| ProtoError::InvalidUtf8)
    }

    /// 读 UUID（16 字节大端）。
    pub fn uuid(&mut self) -> Result<Uuid> {
        let mut b = [0u8; 16];
        b.copy_from_slice(self.take(16)?);
        Ok(Uuid(b))
    }

    /// 读 BitSet：VarInt long 数量 + long 数组。
    pub fn bitset(&mut self) -> Result<Vec<i64>> {
        let n = self.varint()?;
        if n < 0 || n as usize > 64 {
            return Err(ProtoError::Malformed("BitSet 长度异常"));
        }
        let mut out = Vec::with_capacity(n as usize);
        for _ in 0..n {
            out.push(self.i64()?);
        }
        Ok(out)
    }

    /// 读方块坐标。
    pub fn block_pos(&mut self) -> Result<BlockPos> {
        let packed = self.i64()?;
        Ok(BlockPos::new(
            ((packed >> 38) as i32) << 6 >> 6,
            ((packed << 52) >> 52) as i32,
            ((packed << 26) >> 38) as i32,
        ))
    }

    /// 跳过 n 字节。
    pub fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writer::Writer;

    #[test]
    fn varint_roundtrip_all_shapes() {
        for v in [0, 1, 127, 128, 255, 256, 16383, 16384, i32::MAX, -1, -128, i32::MIN] {
            let mut w = Writer::new();
            w.varint(v);
            let bytes = w.into_vec();
            assert_eq!(Reader::new(&bytes).varint().unwrap(), v, "varint({v}) 回读不对");
        }
    }

    #[test]
    fn varint_rejects_six_bytes() {
        let bytes = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01];
        assert_eq!(Reader::new(&bytes).varint(), Err(ProtoError::VarIntTooLong));
    }

    #[test]
    fn eof_is_reported_with_sizes() {
        let bytes = [0x01];
        let err = Reader::new(&bytes).i32().unwrap_err();
        assert_eq!(err, ProtoError::UnexpectedEof { need: 4, have: 1 });
    }

    #[test]
    fn string_roundtrip_and_limit() {
        let mut w = Writer::new();
        w.string("合金引擎 Alloy");
        let bytes = w.into_vec();
        assert_eq!(Reader::new(&bytes).string(16).unwrap(), "合金引擎 Alloy");
    }

    #[test]
    fn string_rejects_overlong() {
        let mut w = Writer::new();
        w.string(&"x".repeat(100));
        let bytes = w.into_vec();
        assert!(matches!(
            Reader::new(&bytes).string(16),
            Err(ProtoError::StringTooLong(_))
        ));
    }

    #[test]
    fn string_rejects_bad_utf8() {
        let bytes = [0x01, 0xFF];
        assert_eq!(Reader::new(&bytes).string(16), Err(ProtoError::InvalidUtf8));
    }

    #[test]
    fn block_pos_roundtrip() {
        for p in [
            BlockPos::new(0, 0, 0),
            BlockPos::new(-1, -64, -1),
            BlockPos::new(1000, 255, -1000),
            BlockPos::new(-33_554_432, 0, 33_554_431),
        ] {
            let mut w = Writer::new();
            w.block_pos(p);
            let bytes = w.into_vec();
            assert_eq!(Reader::new(&bytes).block_pos().unwrap(), p);
        }
    }

    #[test]
    fn uuid_roundtrip() {
        let u = Uuid::from_bytes([7; 16]);
        let mut w = Writer::new();
        w.uuid(&u);
        let bytes = w.into_vec();
        assert_eq!(Reader::new(&bytes).uuid().unwrap(), u);
    }

    #[test]
    fn bitset_roundtrip() {
        let words = [1i64, -2, 0x0F0F];
        let mut w = Writer::new();
        w.bitset(&words);
        let bytes = w.into_vec();
        assert_eq!(Reader::new(&bytes).bitset().unwrap(), words.to_vec());
    }

    #[test]
    fn position_advances_and_remaining_shrinks() {
        let bytes = [1u8, 2, 3, 4];
        let mut r = Reader::new(&bytes);
        assert_eq!(r.remaining(), 4);
        r.u8().unwrap();
        assert_eq!(r.position(), 1);
        assert_eq!(r.remaining(), 3);
        r.skip(3).unwrap();
        assert!(r.is_empty());
    }
}
