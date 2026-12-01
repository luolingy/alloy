//! 进程级 session id。
//!
//! 26.2 的 `clientbound/minecraft:login_finished` 在 `GameProfile` 之后多了一个
//! **16 字节 UUID**（`sessionId`）。来源是 `ServerConnectionListener.getSessionId()`：
//! `volatile UUID`，首次访问时 `UUID.randomUUID()` 并缓存，**整个进程共用一个**。
//!
//! 我们照抄这个语义：懒初始化一次，之后所有登录复用同一个值。

use std::sync::OnceLock;

use alloy_core::Uuid;

static SESSION_ID: OnceLock<Uuid> = OnceLock::new();

/// 取进程级 session id（首次调用时随机生成 v4 UUID）。
pub fn session_id() -> Uuid {
    *SESSION_ID.get_or_init(Uuid::random_v4)
}

/// 仅测试用：覆盖 session id（只允许设置一次）。
#[doc(hidden)]
pub fn set_session_id_for_test(id: Uuid) -> bool {
    SESSION_ID.set(id).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_id_is_stable_within_process() {
        let a = session_id();
        let b = session_id();
        assert_eq!(a, b, "session id 必须进程级复用，不能每次登录都变");
    }

    #[test]
    fn session_id_is_uuid_v4() {
        let id = session_id();
        assert_eq!(id.version(), 4, "session id 应为随机 UUID v4");
        assert_eq!(id.variant(), 2);
    }
}
