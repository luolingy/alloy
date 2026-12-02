//! Alloy 网络层：帧编解码、压缩、连接状态机、服务端主循环、在线玩家表、探针客户端。

pub mod client;
pub mod conn;
pub mod frame;
pub mod lobby;
pub mod server;

pub use client::{CapturedFrame, JoinReport, ProbeClient};
pub use conn::Connection;
pub use frame::{decode_frame_body, encode_frame_body, read_frame, write_frame, FrameError};
pub use lobby::{PeerInfo, PlayerRegistry};
pub use server::{
    handle_connection, handle_connection_with_registry, parse_move, run_server, LogLevel, Movement,
    WorldProvider, PROTOCOL_VERSION, VERSION_NAME,
};
