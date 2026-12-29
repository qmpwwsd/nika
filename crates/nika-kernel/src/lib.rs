//! Shared kernel with no OS calls: op and event types, ids, error codes and `HostClient`.
#![forbid(unsafe_code)]

pub mod base64;
pub mod client;
pub mod commands;
pub mod error;
pub mod frame;
pub mod ids;
pub mod json_out;
pub mod limiter;
pub mod lru;
pub mod ops;
pub mod proc;
pub mod proto;
pub mod stream;
pub mod text;
pub mod view;
