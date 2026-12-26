//! The `control` feature: what a client does with a running agent. `session.view` streams the
//! agent's terminal to the app and `session.resize` claims its size; `session.attach` streams it,
//! with input, to the user's own terminal. `session.keys` types what the user sends from the app,
//! and `session.input` what a person types live into the app's view. `session.stop` interrupts the
//! turn the agent works on, and `session.end` ends the session with Claude's own `/exit`.

mod api;
mod app;

pub(crate) use api::register;
pub(crate) use app::{Activity, ControlService};
#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use app::{alongside, pump, read_client};
