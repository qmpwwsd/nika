//! Frames the server writes within a time limit: every one of them goes through [`send_within`].

use std::time::{Duration, Instant};

use nika_kernel::frame::write_frame;
use nika_platform::channel::{Conn, Until};
use serde::Serialize;

/// Writes `message` as one frame within `limit` in all; `false` when it could not be written. The
/// stream may then stand inside a frame: no other frame may be written on it.
pub(crate) fn send_within(conn: &mut Conn, limit: Duration, message: &impl Serialize) -> bool {
    let mut limited = Until {
        conn,
        deadline: Instant::now() + limit,
    };
    serde_json::to_vec(message).is_ok_and(|body| write_frame(&mut limited, &body).is_ok())
}
