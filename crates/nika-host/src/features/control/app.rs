//! [`ControlService`]: the use cases of the `control` feature.

use std::sync::Arc;

use nika_kernel::error::{ConflictReason, ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use serde_json::{Value, json};

use crate::features::sessions::{ClaimError, Sessions, TermSize, VIEWERS_MAX, View, WatchError};
use crate::shared::pipeline::{RequestCtx, conflict, refusal};

mod stream;

#[cfg(all(test, feature = "test-fakes"))]
pub(crate) use stream::{alongside, pump, read_client};

/// Reaches the terminals of the agents for the app.
pub(crate) struct ControlService {
    sessions: Arc<Sessions>,
}

impl ControlService {
    /// The use cases over the agents of `sessions`.
    pub(crate) const fn new(sessions: Arc<Sessions>) -> Self {
        Self { sessions }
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
        ctx.take_over(place, move |duplex| stream::run(&viewer, view, duplex));
        Ok(json!({}))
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
