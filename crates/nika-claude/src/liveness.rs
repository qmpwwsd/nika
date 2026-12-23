//! Whether the process behind a registry entry still lives (S20).
//!
//! The OS reuses a process id, so the start of the process that has it now is compared with what
//! the entry recorded. What cannot be compared is [`Liveness::Unverified`], never
//! [`Liveness::Same`].

use nika_platform::procinfo::{ProcError, ProcStart, start_time, unix_ms};

use crate::dates::{ctime_ms, iso_ms};
use crate::registry::RegistryEntry;

/// A process that started this long after the entry's last write did not write it, unless its
/// start matches the recorded one to the second: the clock may have been set back since.
const WRITE_SLACK_MS: u64 = 60_000;
/// Every time zone is off UTC by a multiple of this.
const ZONE_STEP_S: u64 = 900;
/// The furthest a local clock is from UTC: 14 hours.
const ZONE_MAX_S: u64 = 50_400;

/// What is known about the process behind an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liveness {
    /// It is gone, or its id now belongs to another process.
    Ended,
    /// The process with that id is the one the entry recorded.
    Same,
    /// A process has that id and nothing shows whether it is the recorded one.
    Unverified,
}

impl Liveness {
    /// Every answer but [`Liveness::Ended`].
    #[must_use]
    pub const fn is_live(self) -> bool {
        !matches!(self, Self::Ended)
    }
}

/// When the process with the entry's id started, as this OS tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OsStart {
    /// Clock ticks since boot (Linux).
    Ticks(u64),
    /// Unix milliseconds (macOS and Windows).
    UnixMs(u64),
}

/// Compares what `entry` recorded with what the OS says about its process id.
fn judge(entry: &RegistryEntry, found: Result<OsStart, ProcError>) -> Liveness {
    match found {
        Err(ProcError::Gone) => Liveness::Ended,
        Err(ProcError::Denied | ProcError::Unreadable) => Liveness::Unverified,
        Ok(OsStart::Ticks(ticks)) => by_ticks(entry.proc_start.as_deref(), ticks),
        Ok(OsStart::UnixMs(ms)) => by_clock(entry, ms),
    }
}

/// Compares what `entry` recorded with what the OS says about its process id now.
#[must_use]
pub fn liveness(entry: &RegistryEntry) -> Liveness {
    judge(entry, start_time(entry.pid).and_then(os_start))
}

fn os_start(start: ProcStart) -> Result<OsStart, ProcError> {
    if cfg!(target_os = "linux") {
        Ok(OsStart::Ticks(start.0))
    } else {
        unix_ms(start)
            .map(OsStart::UnixMs)
            .ok_or(ProcError::Unreadable)
    }
}

/// Linux: the recorded digits are the ticks, compared as text.
fn by_ticks(recorded: Option<&str>, ticks: u64) -> Liveness {
    match recorded {
        Some(text) if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) => {
            same_if(text == ticks.to_string())
        }
        _ => Liveness::Unverified,
    }
}

/// macOS and Windows: the recorded date is compared to the second.
fn by_clock(entry: &RegistryEntry, started: u64) -> Liveness {
    let written = entry.updated_at;
    let younger = written.is_some_and(|at| started > at.saturating_add(WRITE_SLACK_MS));
    let text = entry.proc_start.as_deref();
    if let Some(recorded) = text.and_then(ctime_ms) {
        // A date without a zone may be a local clock. Only the time of the last write closes the
        // gap that leaves, so without it nothing is claimed.
        if written.is_none() {
            return Liveness::Unverified;
        }
        let apart = (started / 1000).abs_diff(recorded / 1000);
        let zone_off = apart <= ZONE_MAX_S && apart.is_multiple_of(ZONE_STEP_S);
        same_if(apart == 0 || (!younger && zone_off))
    } else if let Some(recorded) = text.and_then(iso_ms) {
        same_if(started / 1000 == recorded / 1000)
    } else if younger {
        Liveness::Ended
    } else {
        Liveness::Unverified
    }
}

fn same_if(same: bool) -> Liveness {
    if same {
        Liveness::Same
    } else {
        Liveness::Ended
    }
}

#[cfg(test)]
mod tests;
