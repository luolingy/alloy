//! TCP 帧层：长度前缀 + 可选的 zlib 压缩。
//!
//! 线上格式：
//! ```text
//! [VarInt 帧长][帧体]
//! ```
//! 开启压缩后帧体变成：
//! ```text
//! [VarInt 未压缩长度][zlib(包体)]   // 长度 >= 阈值
//! [VarInt 0][包体原样]              // 长度 <  阈值
//! ```
//!
//! 关键约束（踩过坑）：`Set Compression` 这个包**自己**必须走未压缩帧，
//! 之后的所有包才按新规则编码。写反了客户端会把压缩后的 `0x03` 当成
//! `finish_configuration`，整条链路错乱。

use std::io::{self, Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

/// 单帧上限（防止恶意长度把内存打爆）。官方是 2 MiB 左右，这里放到 8 MiB 以容纳大区块包。
pub const MAX_FRAME_SIZE: usize = 8 * 1024 * 1024;

/// 帧层错误。
#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    /// 帧长超过 [`MAX_FRAME_SIZE`]。
    FrameTooLarge(usize),
    /// 声明了压缩长度但实际为 0，或反之。
    BadCompressionHeader,
    /// 解压后长度与声明不符。
    DecompressedSizeMismatch { declared: usize, actual: usize },
}

impl From<io::Error> for FrameError {
    fn from(e: io::Error) -> Self {
        FrameError::Io(e)
    }
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::Io(e) => write!(f, "IO 错误：{e}"),
            FrameError::FrameTooLarge(n) => write!(f, "帧过大：{n} 字节"),
            FrameError::BadCompressionHeader => write!(f, "压缩头非法"),
            FrameError::DecompressedSizeMismatch { declared, actual } => {
                write!(f, "解压长度不符：声明 {declared}，实际 {actual}")
            }
        }
    }
}

impl std::error::Error for FrameError {}

pub type Result<T> = std::result::Result<T, FrameError>;

/// 把 i32 编成 VarInt 字节。
pub fn encode_varint(value: i32) -> Vec<u8> {
    let mut out = Vec::with_capacity(5);
    let mut v = value as u32;
    loop {
        if v & !0x7F == 0 {
            out.push(v as u8);
            return out;
        }
        out.push(((v & 0x7F) | 0x80) as u8);
        v >>= 7;
    }
}

/// 从 reader 读一个 VarInt（最多 5 字节）。
pub fn read_varint<R: Read>(r: &mut R) -> Result<i32> {
    let mut value: u32 = 0;
    for i in 0..5 {
        let mut b = [0u8; 1];
        r.read_exact(&mut b)?;
        value |= ((b[0] & 0x7F) as u32) << (7 * i);
        if b[0] & 0x80 == 0 {
            return Ok(value as i32);
        }
    }
    Err(FrameError::BadCompressionHeader)
}

/// 用 zlib 压缩。
pub fn zlib_compress(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data)?;
    enc.finish()
}

/// 用 zlib 解压（最多解 `limit` 字节）。
pub fn zlib_decompress(data: &[u8], limit: usize) -> io::Result<Vec<u8>> {
    let mut dec = ZlibDecoder::new(data);
    let mut out = Vec::new();
    dec.by_ref().take(limit as u64).read_to_end(&mut out)?;
    Ok(out)
}

/// 把包体编码成「帧体」（不含外层长度前缀）。
///
/// `threshold = None` 表示未开启压缩。
pub fn encode_frame_body(payload: &[u8], threshold: Option<u32>) -> io::Result<Vec<u8>> {
    match threshold {
        None => Ok(payload.to_vec()),
        Some(t) => {
            if payload.len() >= t as usize {
                let compressed = zlib_compress(payload)?;
                let mut out = encode_varint(payload.len() as i32);
                out.extend_from_slice(&compressed);
                Ok(out)
            } else {
                let mut out = encode_varint(0);
                out.extend_from_slice(payload);
                Ok(out)
            }
        }
    }
}

/// 把「帧体」解回包体。
pub fn decode_frame_body(body: &[u8], threshold: Option<u32>) -> Result<Vec<u8>> {
    match threshold {
        None => Ok(body.to_vec()),
        Some(t) => {
            let mut cursor = io::Cursor::new(body);
            let declared = read_varint(&mut cursor)?;
            let rest = &body[cursor.position() as usize..];
            if declared == 0 {
                // 未压缩，但长度必须小于阈值
                if rest.len() >= t as usize {
                    return Err(FrameError::BadCompressionHeader);
                }
                Ok(rest.to_vec())
            } else {
                let declared = declared as usize;
                if declared > MAX_FRAME_SIZE {
                    return Err(FrameError::FrameTooLarge(declared));
                }
                // 解压到上限再比对长度：只按 declared 截断会把「声明错」掩盖成「正好相等」
                let out = zlib_decompress(rest, MAX_FRAME_SIZE)?;
                if out.len() != declared {
                    return Err(FrameError::DecompressedSizeMismatch {
                        declared,
                        actual: out.len(),
                    });
                }
                Ok(out)
            }
        }
    }
}

/// 写一帧到 writer。
pub fn write_frame<W: Write>(w: &mut W, payload: &[u8], threshold: Option<u32>) -> Result<()> {
    let body = encode_frame_body(payload, threshold)?;
    let prefix = encode_varint(body.len() as i32);
    if let Some(mut dump) = wire_dump() {
        let line = format!("{} {} {}\n", prefix.len(), body.len(), payload.len());
        use std::io::Write as _;
        let _ = dump.write_all(line.as_bytes());
        let _ = dump.write_all(&prefix);
        let _ = dump.write_all(&body);
    }
    w.write_all(&prefix)?;
    w.write_all(&body)?;
    w.flush()?;
    Ok(())
}

/// 调试用：把写出去的原始帧（长度前缀 + 帧体）追加到一个文件。
///
/// `ALLOY_WIRE_DUMP=<path>` 时开启。排查「客户端解码失败但我们自己读得通」的问题：
/// 我们自己写、自己读是自洽的，只有把字节抓下来按 Java 的规则重放才知道差在哪。
fn wire_dump() -> Option<std::fs::File> {
    use std::sync::{Mutex, OnceLock};
    static FILE: OnceLock<Mutex<Option<std::fs::File>>> = OnceLock::new();
    let slot = FILE.get_or_init(|| {
        let file = std::env::var("ALLOY_WIRE_DUMP")
            .ok()
            .and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
        Mutex::new(file)
    });
    slot.lock().ok().and_then(|f| f.as_ref().and_then(|f| f.try_clone().ok()))
}

/// 从 reader 读一帧（返回包体）。
///
/// ★ 只在**没有读超时**的场合用（比如探针客户端）。
/// 服务端连接设了 50ms 读超时来做定时任务，`read_exact` 读到一半超时会把
/// 已读的字节丢掉，之后整条流都错位 —— 那种场合必须用 [`take_frame`]。
pub fn read_frame<R: Read>(r: &mut R, threshold: Option<u32>) -> Result<Vec<u8>> {
    let len = read_varint(r)?;
    if len < 0 {
        return Err(FrameError::BadCompressionHeader);
    }
    let len = len as usize;
    if len > MAX_FRAME_SIZE {
        return Err(FrameError::FrameTooLarge(len));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    decode_frame_body(&body, threshold)
}

/// 从缓冲区里尝试取出一个完整帧（返回包体）。
///
/// - `Ok(Some(body))`：取走一帧，缓冲区里剩下的留给下一次
/// - `Ok(None)`：数据还不够，调用方应该继续读 socket 再试
///
/// 和 [`read_frame`] 的区别是**绝不消费半帧**：数据不够时缓冲区原样不动。
/// 读超时（`WouldBlock` / `TimedOut`）之后接着读也不会丢字节。
pub fn take_frame(buf: &mut Vec<u8>, threshold: Option<u32>) -> Result<Option<Vec<u8>>> {
    let Some((len, prefix_len)) = peek_varint(buf) else {
        return Ok(None);
    };
    if len < 0 {
        return Err(FrameError::BadCompressionHeader);
    }
    let len = len as usize;
    if len > MAX_FRAME_SIZE {
        return Err(FrameError::FrameTooLarge(len));
    }
    let total = prefix_len + len;
    if buf.len() < total {
        return Ok(None);
    }
    let body = buf[prefix_len..total].to_vec();
    buf.drain(..total);
    decode_frame_body(&body, threshold).map(Some)
}

/// 只看不取：从字节切片里读一个 VarInt（不完整或超长返回 `None`）。
fn peek_varint(buf: &[u8]) -> Option<(i32, usize)> {
    let mut value: u32 = 0;
    for i in 0..5 {
        let b = *buf.get(i)?;
        value |= ((b & 0x7F) as u32) << (7 * i);
        if b & 0x80 == 0 {
            return Some((value as i32, i + 1));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_matches_proto_encoding() {
        for v in [0, 1, 127, 128, 256, 65535, i32::MAX] {
            let mut buf = Vec::new();
            buf.extend_from_slice(&encode_varint(v));
            let mut cur = io::Cursor::new(&buf);
            assert_eq!(read_varint(&mut cur).unwrap(), v);
        }
        assert_eq!(encode_varint(256), vec![0x80, 0x02]);
    }

    #[test]
    fn frame_roundtrip_without_compression() {
        let payload = b"hello alloy".to_vec();
        let mut buf = Vec::new();
        write_frame(&mut buf, &payload, None).unwrap();
        let mut cur = io::Cursor::new(&buf);
        assert_eq!(read_frame(&mut cur, None).unwrap(), payload);
    }

    #[test]
    fn frame_roundtrip_with_compression_large() {
        // 大包 → 走压缩分支
        let payload = vec![7u8; 4096];
        let mut buf = Vec::new();
        write_frame(&mut buf, &payload, Some(256)).unwrap();
        // 压缩后应该明显小于原长
        assert!(buf.len() < payload.len(), "4096 个重复字节应该被压缩");
        let mut cur = io::Cursor::new(&buf);
        assert_eq!(read_frame(&mut cur, Some(256)).unwrap(), payload);
    }

    #[test]
    fn frame_roundtrip_with_compression_small() {
        // 小包 → 走「未压缩 + 0 长度头」分支
        let payload = vec![1u8, 2, 3];
        let body = encode_frame_body(&payload, Some(256)).unwrap();
        assert_eq!(body[0], 0x00, "小于阈值时必须写长度 0");
        assert_eq!(decode_frame_body(&body, Some(256)).unwrap(), payload);
    }

    #[test]
    fn threshold_boundary_exactly_256_compresses() {
        let payload = vec![9u8; 256];
        let body = encode_frame_body(&payload, Some(256)).unwrap();
        assert_ne!(body[0], 0x00, "恰好等于阈值时应走压缩分支");
        assert_eq!(decode_frame_body(&body, Some(256)).unwrap(), payload);
    }

    #[test]
    fn threshold_boundary_255_does_not_compress() {
        let payload = vec![9u8; 255];
        let body = encode_frame_body(&payload, Some(256)).unwrap();
        assert_eq!(body[0], 0x00);
    }

    #[test]
    fn compressed_payload_matches_zlib_roundtrip() {
        let payload = b"AlloyProbe".to_vec();
        let c = zlib_compress(&payload).unwrap();
        assert_ne!(c, payload);
        assert_eq!(zlib_decompress(&c, 1024).unwrap(), payload);
    }

    #[test]
    fn oversized_declared_length_is_rejected() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&encode_varint((MAX_FRAME_SIZE + 1) as i32));
        let mut cur = io::Cursor::new(&buf);
        assert!(matches!(read_frame(&mut cur, None), Err(FrameError::FrameTooLarge(_))));
    }

    #[test]
    fn decompressed_size_mismatch_is_rejected() {
        let payload = vec![3u8; 1000];
        let compressed = zlib_compress(&payload).unwrap();
        let mut body = encode_varint(500); // 故意声明错
        body.extend_from_slice(&compressed);
        assert!(matches!(
            decode_frame_body(&body, Some(256)),
            Err(FrameError::DecompressedSizeMismatch { .. })
        ));
    }

    #[test]
    fn uncompressed_body_over_threshold_is_rejected() {
        // 开了压缩却发了个大包且长度头写 0 → 非法
        let mut body = vec![0u8];
        body.extend_from_slice(&vec![1u8; 300]);
        assert!(matches!(
            decode_frame_body(&body, Some(256)),
            Err(FrameError::BadCompressionHeader)
        ));
    }

    #[test]
    fn multiple_frames_in_one_stream() {
        let mut buf = Vec::new();
        for i in 0..5u8 {
            write_frame(&mut buf, &[i; 10], Some(256)).unwrap();
        }
        let mut cur = io::Cursor::new(&buf);
        for i in 0..5u8 {
            assert_eq!(read_frame(&mut cur, Some(256)).unwrap(), vec![i; 10]);
        }
    }
}
