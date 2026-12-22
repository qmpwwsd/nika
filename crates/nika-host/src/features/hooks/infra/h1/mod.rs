//! H1, the hook transport over loopback http (S7): a strict http/1.1 subset on `127.0.0.1:0`.
//!
//! Claude posts each hook to `http://127.0.0.1:<port>/hook/<Event>` with the agent's own hook
//! token. The listener answers `{}` and hands the call to the router; every request it does not
//! accept is refused with a bare status and counted in the log by a constant reason word. Nothing
//! of the request (path, header, token, body) ever reaches a log.
//!
//! The listener is the only part of the host that opens a TCP socket. It reaches the agent table
//! only through the token check it is given, and the router only through the channel it is given.

mod http;
mod listener;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

pub(crate) use listener::{H1Handle, H1Limits, H1Listener, H1Wiring, HookAuth};
