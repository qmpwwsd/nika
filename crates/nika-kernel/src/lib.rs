//! Shared kernel with no OS calls: op and event types, ids, error codes and `HostClient`.
#![forbid(unsafe_code)]

pub mod error;
pub mod ids;
pub mod ops;
