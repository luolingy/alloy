//! 协议阶段与方向。
//!
//! 26.2 的握手链路是四段：`Handshake → Status | Login → Configuration → Play`。
//! packet id 只在「同一阶段 + 同一方向」内唯一，所以查包表必须带这两个维度。

/// 协议阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// 握手（只有一个 serverbound 包，没有 id）。
    Handshake,
    /// 状态查询（多人列表里的 ping）。
    Status,
    /// 登录。
    Login,
    /// 配置（1.20.2+ 引入，注册表与数据包在这一阶段下发）。
    Configuration,
    /// 游戏。
    Play,
}

/// 数据流向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flow {
    /// 服务端 → 客户端。
    Clientbound,
    /// 客户端 → 服务端。
    Serverbound,
}

impl Flow {
    pub fn opposite(self) -> Flow {
        match self {
            Flow::Clientbound => Flow::Serverbound,
            Flow::Serverbound => Flow::Clientbound,
        }
    }
}

impl Stage {
    /// 握手包里的 `next_state` 值。
    pub fn next_state_value(self) -> i32 {
        match self {
            Stage::Status => 1,
            Stage::Login => 2,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_state_values_match_vanilla() {
        assert_eq!(Stage::Status.next_state_value(), 1);
        assert_eq!(Stage::Login.next_state_value(), 2);
    }

    #[test]
    fn flow_opposite_is_involutive() {
        assert_eq!(Flow::Clientbound.opposite().opposite(), Flow::Clientbound);
    }
}
