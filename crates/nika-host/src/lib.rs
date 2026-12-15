//! Sessions, guards, spawn and limits, hooks, stores and the local channel server.
#![forbid(unsafe_code)]

mod compose;
mod features;
mod shared;

use std::convert::Infallible;

use nika_platform::channel::Listener;
use nika_platform::user::Owner;

/// Serves the host's channel on the calling thread, for ever.
///
/// Every client that connects to `listener` gets a thread of its own, and its frames go through the
/// host's stage pipeline. A connection whose peer runs as a user other than `owner` is dropped
/// before a frame is read. A failure with one client, whether its accept, its frames or its
/// thread, ends that connection only. The function never returns: the host stops by ending its
/// process.
#[allow(
    clippy::must_use_candidate,
    reason = "the function never returns, so there is no value to use"
)]
pub fn serve(listener: &Listener, owner: &Owner) -> Infallible {
    compose::serve(listener, owner)
}
