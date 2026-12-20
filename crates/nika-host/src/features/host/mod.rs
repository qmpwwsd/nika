//! The `host` feature: the host's own ops, `hello`, `ping`, `status` and `shutdown`.

mod api;
mod app;
mod domain;
mod infra;

pub(crate) use api::register;
pub(crate) use app::HostService;
