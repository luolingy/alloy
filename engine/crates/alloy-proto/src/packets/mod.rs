//! 各个阶段的具体包编码器。
//!
//! 约定：每个 `write_*` 函数把**完整包体**（含 packet id）写进 [`Writer`]，
//! 不含外层的长度前缀与压缩 —— 那些由 `alloy-net` 的帧层负责。

pub mod config;
pub mod login;
pub mod play;
pub mod status;
