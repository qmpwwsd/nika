//! The adapters of the `hooks` feature: the channel the transports send into, and the thread that
//! keeps held calls until they are answered.

pub(crate) mod channel;
#[cfg(test)]
pub(crate) mod fake;
pub(crate) mod h1;
pub(crate) mod ingress;
pub(crate) mod live;
pub(crate) mod parker;
