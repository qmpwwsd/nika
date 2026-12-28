//! What the page may ask of the host, and how much of it at once. Every op has a row, so a new
//! op does not compile until it has one.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::MAX_FRAME_BYTES;
use nika_kernel::ops::OpName;
use nika_kernel::proto::Request;
use serde_json::Value;

use crate::commands::refusal;

/// How many calls of the page may run at once. One that timed out still counts until its thread
/// ends.
pub(crate) const CALLS_AT_ONCE: usize = 16;

/// Whether the page may ask for an op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageMay {
    Ask,
    /// The word is the `reason` of the refusal.
    Never(&'static str),
}

/// The table of the bridge: one arm for each op and no `_`.
pub(crate) fn page_may(op: OpName) -> PageMay {
    match op {
        // The shell's own. A shutdown from the page would need the user's yes first.
        OpName::Hello | OpName::HookDeliver | OpName::Shutdown => PageMay::Never("shell"),
        // A path enters from the native picker, which `pick_folder` owns.
        OpName::ProjectsAdd => PageMay::Never("picker"),
        // After its answer such a connection carries stream frames only, which would end the
        // shell's call connection; a resize needs an open view.
        OpName::SessionView | OpName::SessionAttach | OpName::SessionResize => {
            PageMay::Never("stream")
        }
        // The link sends the first two over its event connection.
        OpName::Subscribe
        | OpName::Unsubscribe
        | OpName::Ping
        | OpName::Status
        | OpName::AgentSpawn
        | OpName::SnapshotGet
        | OpName::CommandsList
        | OpName::ProjectsList
        | OpName::ProjectsRemove
        | OpName::ProjectsSettingsGet
        | OpName::ProjectsSettingsSet
        | OpName::SettingsGet
        | OpName::SettingsSet
        | OpName::NoticesSeen
        | OpName::ModelsList
        | OpName::ModesList
        | OpName::TemplatesList
        | OpName::KindsList
        | OpName::KindsSave
        | OpName::HistoryPage
        | OpName::SubagentPage
        | OpName::ImageGet
        | OpName::ReportGet
        | OpName::UsageSummary
        | OpName::PluginsList
        | OpName::PluginsInfo
        | OpName::SkillsList
        | OpName::SkillsInfo
        | OpName::ItemSet
        | OpName::SkillsPreview
        | OpName::SkillsApply
        | OpName::HiddenList
        | OpName::SessionRemove
        | OpName::SessionUnhide
        | OpName::SessionKeys
        | OpName::SessionInput
        | OpName::SessionStop
        | OpName::SessionEnd
        | OpName::GroupRemove
        | OpName::GroupUnhide => PageMay::Ask,
    }
}

/// The args of a request the page may make, given back as they came.
pub(crate) fn checked(op: &str, args: Value) -> Result<Value, ErrorBody> {
    let op = OpName::parse(op).ok_or_else(|| refusal(ErrorCode::Unsupported, None))?;
    if let PageMay::Never(reason) = page_may(op) {
        return Err(refusal(ErrorCode::Forbidden, Some(reason)));
    }
    if !args.is_object() {
        return Err(refusal(ErrorCode::Invalid, None));
    }
    // Measured as it would be written, with the longest id.
    let request = Request::new(u32::MAX, op.as_str(), args);
    let fits = serde_json::to_vec(&request)
        .is_ok_and(|frame| u32::try_from(frame.len()).is_ok_and(|len| len <= MAX_FRAME_BYTES));
    if !fits {
        return Err(refusal(ErrorCode::Invalid, None));
    }
    Ok(request.args)
}

/// Places for work that runs at once. A [`Slot`] holds one until it is dropped.
pub(crate) struct Slots {
    used: Arc<AtomicUsize>,
    most: usize,
}

/// One taken place.
pub(crate) struct Slot(Arc<AtomicUsize>);

impl Slots {
    pub(crate) fn new(most: usize) -> Self {
        Self {
            used: Arc::default(),
            most,
        }
    }

    /// Takes a place, or `None` when all are taken.
    pub(crate) fn claim(&self) -> Option<Slot> {
        let most = self.most;
        self.used
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |used| {
                (used < most).then(|| used + 1)
            })
            .ok()
            .map(|_| Slot(Arc::clone(&self.used)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
