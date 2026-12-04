//! 26.2 协议编解码。
//!
//! 分层：
//! - [`writer`] / [`reader`]：字节原语（VarInt、字符串、UUID、BitSet…）
//! - [`ids`]：用到的 packet id 常量（与 [`generated_packets`] 对拍）
//! - [`generated_packets`]：从官方 jar 提取的**全量**包表（由工具生成，勿手改）
//! - [`nbt`]：最小 NBT 编码器（聊天/断开原因的文本组件走 NBT，不是 JSON）
//! - [`packets`]：每个包的编码/解码函数
//! - [`session`]：进程级 session id（26.2 的 `login_finished` 新增字段）

pub mod generated_packets;
pub mod ids;
pub mod nbt;
pub mod packets;
pub mod reader;
pub mod session;
pub mod stage;
pub mod writer;

pub use reader::{ProtoError, Reader, Result};
pub use session::session_id;
pub use stage::{Flow, Stage};
pub use writer::Writer;
