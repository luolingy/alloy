//! UUID：离线模式（v3，名字派生）与随机（v4，进程级 session id）。

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::md5;

/// 128 位 UUID，按**大端网络序**存储（与协议线上的 16 字节一致）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uuid(pub [u8; 16]);

impl Uuid {
    pub const NIL: Uuid = Uuid([0; 16]);

    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Uuid(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// 版本号（高 4 位在第 6 字节）。
    pub fn version(&self) -> u8 {
        self.0[6] >> 4
    }

    /// 变体号（第 8 字节高 2 位）。
    pub fn variant(&self) -> u8 {
        self.0[8] >> 6
    }

    /// 离线模式 UUID：`UUID.nameUUIDFromBytes("OfflinePlayer:<name>")` 的等价实现。
    ///
    /// Java 的 `nameUUIDFromBytes` 就是 MD5，然后：
    /// - `byte[6] = (byte[6] & 0x0f) | 0x30`（版本 3）
    /// - `byte[8] = (byte[8] & 0x3f) | 0x80`（IETF 变体）
    pub fn offline_player(name: &str) -> Self {
        let mut digest = md5::digest(format!("OfflinePlayer:{name}").as_bytes());
        digest[6] = (digest[6] & 0x0f) | 0x30;
        digest[8] = (digest[8] & 0x3f) | 0x80;
        Uuid(digest)
    }

    /// 随机 UUID v4。用 `RandomState` 取操作系统熵，不需要额外依赖。
    pub fn random_v4() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut bytes = [0u8; 16];

        // 两轮：每轮用一个新 RandomState（内部种子来自 OS），混入计数器和时间
        for round in 0usize..2 {
            use std::collections::hash_map::RandomState;
            use std::hash::{BuildHasher, Hasher};
            let mut h = RandomState::new().build_hasher();
            h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
            h.write_u32(round as u32);
            let mixed = h.finish();
            bytes[round * 8..round * 8 + 8].copy_from_slice(&mixed.to_le_bytes());
        }

        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Uuid(bytes)
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13],
            b[14], b[15]
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_is_v3() {
        let u = Uuid::offline_player("Notch");
        assert_eq!(u.version(), 3);
        assert_eq!(u.variant(), 2); // IETF 变体 = 10xx
    }

    #[test]
    fn offline_uuid_is_deterministic() {
        assert_eq!(Uuid::offline_player("crhy123"), Uuid::offline_player("crhy123"));
        assert_ne!(Uuid::offline_player("a"), Uuid::offline_player("b"));
    }

    /// 与 Java 的 `UUID.nameUUIDFromBytes` 对拍：这里硬编码一个已知结果。
    #[test]
    fn offline_uuid_matches_java() {
        // Java: UUID.nameUUIDFromBytes("OfflinePlayer:AlloyProbe".getBytes(UTF_8))
        // 抓包里真实 26.2 服务端为 AlloyProbe 下发的 UUID 是
        // 8d4595d6-a6da-3652-bb70-e8b862d6de7e
        let u = Uuid::offline_player("AlloyProbe");
        assert_eq!(
            u.to_string(),
            "8d4595d6-a6da-3652-bb70-e8b862d6de7e",
            "离线 UUID 必须与官方服务端逐字节一致"
        );
    }

    #[test]
    fn random_uuid_is_v4_and_unique() {
        let a = Uuid::random_v4();
        let b = Uuid::random_v4();
        assert_eq!(a.version(), 4);
        assert_eq!(a.variant(), 2);
        assert_ne!(a, b);
    }

    #[test]
    fn display_matches_java_format() {
        let u = Uuid::from_bytes([
            0x8d, 0x45, 0x95, 0xd6, 0xa6, 0xda, 0x36, 0x52, 0xbb, 0x70, 0xe8, 0xb8, 0x62, 0xd6,
            0xde, 0x7e,
        ]);
        assert_eq!(u.to_string(), "8d4595d6-a6da-3652-bb70-e8b862d6de7e");
    }
}
