//! The `host` feature: the host's own ops, `hello`, `ping`, `status` and `shutdown`, and the
//! hardening of its own process before it listens.

mod api;
mod app;
mod domain;
mod infra;

pub(crate) use api::register;
pub(crate) use app::{HostService, harden_then};
pub(crate) use domain::Hardening;
pub use domain::HardeningError;
pub(crate) use infra::PlatformHardening;
