//! The wiring of the agents' terminals to what the app does with them.

use std::sync::Arc;

use crate::features::control::ControlService;
use crate::features::sessions::Sessions;

/// The use cases that reach the terminals of the agents in `sessions`.
pub(super) fn control(sessions: &Arc<Sessions>) -> Arc<ControlService> {
    Arc::new(ControlService::new(Arc::clone(sessions)))
}
