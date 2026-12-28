//! [`ControlService`]: the use cases of the `control` feature.

use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use nika_kernel::proto::AgentRow;
use serde_json::{Value, json};

use crate::features::sessions::{
    ClaimError, Refused, Sessions, TermSize, VIEWERS_MAX, View, WatchError,
};
use crate::shared::caller::Caller;
use crate::shared::pipeline::{RequestCtx, conflict, refusal};

mod activity;
#[cfg(test)]
#[cfg(feature = "test-fakes")]
mod drawn_tests;
mod end;
mod input;
mod keys;
mod stop;
mod stream;

pub(crate) use activity::Activity;
pub(super) use end::EndBy;
pub(super) use keys::KeysAsk;

/// The error answer of a refusal of the guarded writer.
fn refused(why: Refused) -> ErrorBody {
    match why {
        Refused::Why(reason) => conflict(reason, None),
        Refused::Rate => refusal(ErrorCode::RateLimited),
        Refused::Unavailable => refusal(ErrorCode::Unavailable),
    }
}

#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use stream::{alongside, pump, read_client};

/// Reaches the terminals of the agents for the app.
pub(crate) struct ControlService {
    sessions: Arc<Sessions>,
    activity: Arc<Activity>,
}

impl ControlService {
    /// The use cases over the agents of `sessions`, which tell `activity` of each attach.
    pub(crate) const fn new(sessions: Arc<Sessions>, activity: Arc<Activity>) -> Self {
        Self { sessions, activity }
    }

    /// Opens the app's view of the agent `id`, see [`open`](Self::open).
    pub(super) fn view(
        &self,
        ctx: &RequestCtx,
        id: &AgentId,
        size: TermSize,
    ) -> Result<Value, ErrorBody> {
        self.open(ctx, id, View::App, size)
    }

    /// Attaches the user's terminal to the agent `id`, see [`open`](Self::open).
    pub(super) fn attach(
        &self,
        ctx: &RequestCtx,
        id: &AgentId,
        size: TermSize,
    ) -> Result<Value, ErrorBody> {
        self.open(ctx, id, View::Attach, size)
    }

    /// Opens a `view` of the agent `id` at `size` and hands the connection to it, after the answer.
    ///
    /// The order matters: the stream place is taken before the viewer, so that a host with no
    /// place left changes no size.
    fn open(
        &self,
        ctx: &RequestCtx,
        id: &AgentId,
        view: View,
        size: TermSize,
    ) -> Result<Value, ErrorBody> {
        let terminal = self.sessions.terminal(id).ok_or_else(|| self.absent(id))?;
        let place = ctx.stream_place()?;
        let viewer = terminal.watch(view, size).map_err(|why| match why {
            WatchError::Unavailable => refusal(ErrorCode::Unavailable),
            WatchError::Ended => conflict(ConflictReason::Ended, None),
            WatchError::Full => {
                let detail = json!({"scope": "viewers", "max": VIEWERS_MAX});
                conflict(ConflictReason::Limit, Some(detail))
            }
        })?;
        let badge = (view == View::Attach)
            .then(|| self.row(id))
            .flatten()
            .map(|row| (Arc::clone(&self.activity), row));
        // Runs once the answer is out, so a connection lost before that tells nothing.
        ctx.take_over(place, move |duplex| {
            let _attached = badge.map(|(activity, row)| activity.attached(row));
            // Declared after it, so dropped before it: the terminal is no longer counted when
            // the app reads that it detached.
            let viewer = viewer;
            stream::run(&viewer, view, duplex);
        });
        Ok(json!({}))
    }

    /// The agent `id` as its items name it.
    fn row(&self, id: &AgentId) -> Option<AgentRow> {
        let rows = self.sessions.rows(&Caller::User);
        rows.into_iter().find(|row| row.id == *id)
    }

    /// Claims `size` for the app views of the agent `id`. The answer may come up to
    /// [`Waits::size_every`](crate::features::sessions::Waits) before the size is in force: the
    /// terminal keeps one pace for all claims.
    pub(super) fn resize(&self, id: &AgentId, size: TermSize) -> Result<Value, ErrorBody> {
        let terminal = self.sessions.terminal(id).ok_or_else(|| self.absent(id))?;
        terminal.claim_app(size).map_err(|why| match why {
            ClaimError::Unavailable => refusal(ErrorCode::Unavailable),
            ClaimError::Ended => conflict(ConflictReason::Ended, None),
            ClaimError::NoView => conflict(ConflictReason::NoView, None),
        })?;
        Ok(json!({}))
    }

    /// Why the agent `id` has no terminal: the table does not know it, or it has ended.
    fn absent(&self, id: &AgentId) -> ErrorBody {
        if self.sessions.is_known(id) {
            conflict(ConflictReason::Ended, None)
        } else {
            refusal(ErrorCode::NotFound)
        }
    }
}
