//! The `host` feature: the host's own ops, `hello`, `ping`, `status` and `shutdown`, the ops that
//! show the app what the host knows (`snapshot.get`, `subscribe` and `unsubscribe`), and the
//! hardening of its own process before it listens.

mod api;
mod app;
mod domain;
mod infra;

pub(crate) use api::{register, register_views};
// The ticker's tests, which are built with the fakes, use the same rig.
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use app::tests::views as fake_views;
pub(crate) use app::{HostService, ViewService, harden_then};
pub(crate) use domain::Hardening;
pub use domain::HardeningError;
pub(crate) use infra::PlatformHardening;
