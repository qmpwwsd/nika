//! The `control` feature: what the app does with a running agent. `session.view` streams the
//! agent's terminal over the connection and `session.resize` claims its size.

mod api;
mod app;

pub(crate) use api::register;
pub(crate) use app::ControlService;
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use app::alongside;
