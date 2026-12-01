//! 协议写入器。
//!
//! 所有方法都是「写进内部 `Vec<u8>`」，不做边界检查（写没有失败的可能）。
//! 读那边见 [`crate::reader::Reader`]。

use alloy_core::{BlockPos, Uuid};

/// 协议包体构造器。
#[derive(Debug, Default, Clone)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Writer { buf: Vec::new() }
    }

    /// 预留容量，避免频繁扩容（区块包会写到 100 KiB 以上）。
    pub fn with_capacity(cap: usize) -> Self {
        Writer {
            buf: Vec::with_capacity(cap),
        }
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }

    /// 取出内部 buffer 并清空（复用分配用）。
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }

    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.buf.push(v);
        self
    }

    pub fn i8(&mut self, v: i8) -> &mut Self {
        self.buf.push(v as u8);
        self
    }

    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.buf.push(if v { 1 } else { 0 });
        self
    }

    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    pub fn i64(&mut self, v: i64) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }

    pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(v);
        self
    }

    /// VarInt：7 位一组，最高位是续位；负数固定 5 字节（32 位补码）。
    pub fn varint(&mut self, value: i32) -> &mut Self {
        let mut v = value as u32;
        loop {
            if v & !0x7F == 0 {
                self.buf.push(v as u8);
                break;
            }
            self.buf.push(((v & 0x7F) | 0x80) as u8);
            v >>= 7;
        }
        self
    }

    /// VarLong：同 VarInt，64 位。
    pub fn varlong(&mut self, value: i64) -> &mut Self {
        let mut v = value as u64;
        loop {
            if v & !0x7F == 0 {
                self.buf.push(v as u8);
                break;
            }
            self.buf.push(((v & 0x7F) | 0x80) as u8);
            v >>= 7;
        }
        self
    }

    /// 字符串：VarInt 字节长度 + UTF-8。
    pub fn string(&mut self, s: &str) -> &mut Self {
        self.varint(s.len() as i32);
        self.buf.extend_from_slice(s.as_bytes());
        self
    }

    /// 资源位置（`minecraft:overworld`），线格式就是字符串。
    pub fn resource_location(&mut self, s: &str) -> &mut Self {
        self.string(s)
    }

    /// UUID：16 字节大端。
    pub fn uuid(&mut self, u: &Uuid) -> &mut Self {
        self.buf.extend_from_slice(u.as_bytes());
        self
    }

    /// BitSet：VarInt long 数量 + 每个 long 大端。
    ///
    /// 注意：Java 的 `BitSet.toLongArray()` 会**裁掉尾部全 0 的 long**，
    /// 所以这里不做补齐 —— 补了长度就对不上（26 层掩码会变成 32 层）。
    pub fn bitset(&mut self, words: &[i64]) -> &mut Self {
        self.varint(words.len() as i32);
        for w in words {
            self.i64(*w);
        }
        self
    }

    /// 方块坐标：`((x & 0x3FFFFFF) << 38) | ((z & 0x3FFFFFF) << 12) | (y & 0xFFF)`。
    pub fn block_pos(&mut self, p: BlockPos) -> &mut Self {
        let packed = ((p.x as i64 & 0x3FF_FFFF) << 38)
            | ((p.z as i64 & 0x3FF_FFFF) << 12)
            | (p.y as i64 & 0xFFF);
        self.i64(packed)
    }

    /// 可选项：bool + 值。
    pub fn optional<T>(&mut self, v: Option<T>, f: impl FnOnce(&mut Self, T)) -> &mut Self {
        match v {
            Some(v) => {
                self.bool(true);
                f(self, v);
            }
            None => {
                self.bool(false);
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_known_encodings() {
        let cases: &[(i32, &[u8])] = &[
            (0, &[0x00]),
            (1, &[0x01]),
            (127, &[0x7F]),
            (128, &[0x80, 0x01]),
            (255, &[0xFF, 0x01]),
            (256, &[0x80, 0x02]),
            (2147483647, &[0xFF, 0xFF, 0xFF, 0xFF, 0x07]),
            (-1, &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
            (-2147483648, &[0x80, 0x80, 0x80, 0x80, 0x08]),
        ];
        for (value, expected) in cases {
            let mut w = Writer::new();
            w.varint(*value);
            assert_eq!(w.as_slice(), *expected, "varint({value}) 编码不对");
        }
    }

    #[test]
    fn varint_compression_threshold_256() {
        // 抓包里 Set Compression(256) 是 80 02
        let mut w = Writer::new();
        w.varint(256);
        assert_eq!(w.as_slice(), &[0x80, 0x02]);
    }

    #[test]
    fn varlong_roundtrip_extremes() {
        for v in [0i64, 1, -1, i64::MAX, i64::MIN, 1 << 40] {
            let mut w = Writer::new();
            w.varlong(v);
            let bytes = w.into_vec();
            let mut r = crate::reader::Reader::new(&bytes);
            assert_eq!(r.varlong().unwrap(), v);
        }
    }

    #[test]
    fn string_is_length_prefixed_utf8() {
        let mut w = Writer::new();
        w.string("AlloyProbe");
        // 抓包实测：0a + "AlloyProbe"
        let mut expected = vec![10u8];
        expected.extend_from_slice(b"AlloyProbe");
        assert_eq!(w.as_slice(), expected);
    }

    #[test]
    fn string_handles_multibyte_utf8() {
        let mut w = Writer::new();
        w.string("合金");
        // 每个汉字 3 字节 → 长度前缀 6
        assert_eq!(w.as_slice()[0], 6);
        assert_eq!(w.len(), 7);
    }

    #[test]
    fn uuid_writes_16_big_endian_bytes() {
        let u = Uuid::from_bytes([0x8d, 0x45, 0x95, 0xd6, 0xa6, 0xda, 0x36, 0x52, 0xbb, 0x70, 0xe8, 0xb8, 0x62, 0xd6, 0xde, 0x7e]);
        let mut w = Writer::new();
        w.uuid(&u);
        assert_eq!(w.len(), 16);
        assert_eq!(&w.as_slice()[0..2], &[0x8d, 0x45]);
        assert_eq!(w.as_slice()[15], 0x7e);
    }

    #[test]
    fn bitset_trims_like_java() {
        // 只写给定的 long 数量，不做补齐
        let mut w = Writer::new();
        w.bitset(&[0x0102_0304_0506_0708u64 as i64]);
        assert_eq!(w.as_slice()[0], 1); // 长度 1
        assert_eq!(w.len(), 9);
        assert_eq!(&w.as_slice()[1..3], &[0x01, 0x02]);
    }

    #[test]
    fn bitset_empty_is_single_zero() {
        let mut w = Writer::new();
        w.bitset(&[]);
        assert_eq!(w.as_slice(), &[0x00]);
    }

    #[test]
    fn block_pos_packing_matches_vanilla() {
        let mut w = Writer::new();
        w.block_pos(BlockPos::new(0, 0, 0));
        assert_eq!(w.as_slice(), &[0u8; 8]);

        let mut w = Writer::new();
        w.block_pos(BlockPos::new(1, 0, 0));
        assert_eq!(i64::from_be_bytes(w.as_slice().try_into().unwrap()), 1i64 << 38);
    }

    #[test]
    fn negative_block_pos_preserves_sign_bits() {
        let mut w = Writer::new();
        w.block_pos(BlockPos::new(-1, -64, -1));
        let packed = i64::from_be_bytes(w.as_slice().try_into().unwrap());
        assert_eq!(packed & 0xFFF, 0xFC0); // y = -64
        assert_eq!((packed >> 38) & 0x3FF_FFFF, 0x3FF_FFFF); // x = -1
    }

    #[test]
    fn optional_some_and_none() {
        let mut w = Writer::new();
        w.optional(Some(7i32), |w, v| {
            w.varint(v);
        });
        assert_eq!(w.as_slice(), &[0x01, 0x07]);

        let mut w = Writer::new();
        w.optional(None::<i32>, |w, v| {
            w.varint(v);
        });
        assert_eq!(w.as_slice(), &[0x00]);
    }
}
