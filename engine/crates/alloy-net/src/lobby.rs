//! 在线玩家表 + 广播。
//!
//! 每条连接一个线程，读循环里带 50ms 超时；超时就顺手把自己收件箱
//! （`mpsc::Receiver`）里的包写出去。这样**不需要单独的写线程**，
//! 也不会出现两个线程同时往同一个 `TcpStream` 写导致的帧交错。

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;

use alloy_core::Uuid;

/// 一个在线玩家的公开状态。
#[derive(Debug, Clone)]
pub struct PeerInfo {
    /// 实体 ID（服务端分配，进服后不再变）。
    pub entity_id: i32,
    pub name: String,
    pub uuid: Uuid,
    pub pos: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
    pub game_mode: u8,
    pub on_ground: bool,
}

impl PeerInfo {
    pub fn new(entity_id: i32, name: impl Into<String>, uuid: Uuid, pos: (f64, f64, f64)) -> Self {
        PeerInfo {
            entity_id,
            name: name.into(),
            uuid,
            pos,
            yaw: 0.0,
            pitch: 0.0,
            game_mode: 1,
            on_ground: true,
        }
    }
}

/// 在线玩家表。所有方法都短临界区，不跨 await / 不做 IO。
#[derive(Default)]
pub struct PlayerRegistry {
    peers: Mutex<HashMap<i32, (PeerInfo, Sender<Vec<u8>>)>>,
}

impl std::fmt::Debug for PlayerRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerRegistry")
            .field("online", &self.len())
            .finish()
    }
}

impl PlayerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.peers.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 注册一个玩家，返回**注册前**已在线的其他人（用于给他补发对方信息）。
    pub fn join(&self, info: PeerInfo) -> (Receiver<Vec<u8>>, Vec<PeerInfo>) {
        let (tx, rx) = mpsc::channel();
        let mut guard = self.peers.lock().unwrap();
        let existing: Vec<PeerInfo> = guard
            .values()
            .map(|(p, _)| p.clone())
            .filter(|p| p.entity_id != info.entity_id)
            .collect();
        guard.insert(info.entity_id, (info, tx));
        (rx, existing)
    }

    /// 注销，返回被移除的玩家（用于通知别人）。
    pub fn leave(&self, entity_id: i32) -> Option<PeerInfo> {
        self.peers
            .lock()
            .unwrap()
            .remove(&entity_id)
            .map(|(info, _)| info)
    }

    /// 当前在线快照。
    pub fn snapshot(&self) -> Vec<PeerInfo> {
        self.peers
            .lock()
            .unwrap()
            .values()
            .map(|(p, _)| p.clone())
            .collect()
    }

    /// 更新某个玩家的位置/朝向，返回是否命中。
    pub fn update_movement(
        &self,
        entity_id: i32,
        pos: (f64, f64, f64),
        yaw: f32,
        pitch: f32,
        on_ground: bool,
    ) -> bool {
        let mut guard = self.peers.lock().unwrap();
        match guard.get_mut(&entity_id) {
            Some((p, _)) => {
                p.pos = pos;
                p.yaw = yaw;
                p.pitch = pitch;
                p.on_ground = on_ground;
                true
            }
            None => false,
        }
    }

    /// 投递给除 `except` 之外的所有在线玩家。
    pub fn broadcast_except(&self, except: i32, packet: Vec<u8>) {
        let guard = self.peers.lock().unwrap();
        for (id, (_, tx)) in guard.iter() {
            if *id != except {
                // 收件箱满了说明对端消费不过来，丢掉这个包而不是阻塞整个服务端
                let _ = tx.send(packet.clone());
            }
        }
    }

    /// 投递给所有人（含发送者自己）。
    pub fn broadcast(&self, packet: Vec<u8>) {
        let guard = self.peers.lock().unwrap();
        for (_, tx) in guard.values() {
            let _ = tx.send(packet.clone());
        }
    }

    /// 只投递给某一个玩家。目标不在线时静默丢弃。
    pub fn send_to(&self, entity_id: i32, packets: &[Vec<u8>]) {
        let guard = self.peers.lock().unwrap();
        if let Some((_, tx)) = guard.get(&entity_id) {
            for p in packets {
                let _ = tx.send(p.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(id: i32, name: &str) -> PeerInfo {
        PeerInfo::new(id, name, Uuid::offline_player(name), (0.0, 64.0, 0.0))
    }

    #[test]
    fn join_returns_existing_peers_only() {
        let reg = PlayerRegistry::new();
        let (_rx_a, a_existing) = reg.join(peer(1, "a"));
        assert!(a_existing.is_empty(), "第一个进来的看不到别人");

        let (_rx_b, b_existing) = reg.join(peer(2, "b"));
        assert_eq!(b_existing.len(), 1);
        assert_eq!(b_existing[0].name, "a");
    }

    #[test]
    fn join_does_not_return_self_on_rejoin() {
        let reg = PlayerRegistry::new();
        let (_rx, _) = reg.join(peer(1, "a"));
        let (_rx2, existing) = reg.join(peer(1, "a"));
        assert!(existing.is_empty(), "同 id 重进不该把自己当成「已在线的别人」");
    }

    #[test]
    fn leave_removes_and_returns_info() {
        let reg = PlayerRegistry::new();
        let (_rx, _) = reg.join(peer(7, "g"));
        assert_eq!(reg.len(), 1);
        let info = reg.leave(7).unwrap();
        assert_eq!(info.name, "g");
        assert!(reg.is_empty());
        assert!(reg.leave(7).is_none(), "重复注销返回 None");
    }

    #[test]
    fn broadcast_except_skips_sender() {
        let reg = PlayerRegistry::new();
        let (rx_a, _) = reg.join(peer(1, "a"));
        let (rx_b, _) = reg.join(peer(2, "b"));

        reg.broadcast_except(1, vec![0xAA]);
        assert!(rx_a.try_recv().is_err(), "发送者自己不该收到");
        assert_eq!(rx_b.try_recv().unwrap(), vec![0xAA]);
    }

    #[test]
    fn broadcast_reaches_everyone() {
        let reg = PlayerRegistry::new();
        let (rx_a, _) = reg.join(peer(1, "a"));
        let (rx_b, _) = reg.join(peer(2, "b"));
        reg.broadcast(vec![0x01, 0x02]);
        assert_eq!(rx_a.try_recv().unwrap(), vec![0x01, 0x02]);
        assert_eq!(rx_b.try_recv().unwrap(), vec![0x01, 0x02]);
    }

    #[test]
    fn update_movement_hits_known_player() {
        let reg = PlayerRegistry::new();
        let (_rx, _) = reg.join(peer(3, "c"));
        assert!(reg.update_movement(3, (10.0, 70.0, -5.0), 90.0, 0.0, true));
        let snap = reg.snapshot();
        assert_eq!(snap[0].pos, (10.0, 70.0, -5.0));
        assert_eq!(snap[0].yaw, 90.0);
        assert!(!reg.update_movement(99, (0.0, 0.0, 0.0), 0.0, 0.0, false));
    }
}
