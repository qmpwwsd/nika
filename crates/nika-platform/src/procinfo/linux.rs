//! Linux: the start time from `/proc/<pid>/stat`, the program from `/proc/<pid>/exe`.
//!
//! The parser is a pure function over bytes, so it is tested on every OS with fixture lines.

use super::{ProcError, ProcStart};

#[cfg(target_os = "linux")]
pub(super) use self::os::{executable, start_time};

/// The most bytes read from a stat file. A real line is well under 1 KiB: the command name is at
/// most 15 bytes and the other 50 fields are numbers. A read that fills the limit may have been
/// cut, and counts as unreadable.
const STAT_LIMIT: usize = 4096;

/// The number of the start time field, counting from 1 over the whole line (`pid` is 1, the
/// command name 2, the state 3).
const START_FIELD: usize = 22;

/// The number of the first field after the command name: the state.
const STATE_FIELD: usize = 3;

/// The start time of a process from the content of its `/proc/<pid>/stat`.
///
/// The command name (field 2) sits in parentheses and may hold spaces and `)` itself, so the
/// fields are counted from the last `)`. A zombie (`Z`) or a dead process (`X`) is
/// [`ProcError::Gone`]. Anything else that is not a whole, well-formed line is
/// [`ProcError::Unreadable`]; the start time counts only when a field follows it, because a
/// line cut inside it would give a smaller number that looks valid.
pub(super) fn start_from_stat(bytes: &[u8]) -> Result<ProcStart, ProcError> {
    if bytes.len() >= STAT_LIMIT {
        return Err(ProcError::Unreadable);
    }
    let close = bytes
        .iter()
        .rposition(|&b| b == b')')
        .ok_or(ProcError::Unreadable)?;
    let mut fields = bytes[close + 1..]
        .split(u8::is_ascii_whitespace)
        .filter(|field| !field.is_empty());
    match fields.next().ok_or(ProcError::Unreadable)? {
        b"Z" | b"X" => return Err(ProcError::Gone),
        [_] => {}
        _ => return Err(ProcError::Unreadable),
    }
    let start = fields
        .nth(START_FIELD - STATE_FIELD - 1)
        .ok_or(ProcError::Unreadable)?;
    fields.next().ok_or(ProcError::Unreadable)?;
    parse_decimal(start)
        .map(ProcStart)
        .ok_or(ProcError::Unreadable)
}

/// A plain unsigned decimal number: digits only, no sign, and it fits a `u64`.
fn parse_decimal(field: &[u8]) -> Option<u64> {
    if field.is_empty() || !field.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(field).ok()?.parse().ok()
}

/// The reads of `/proc`. Built only for Linux, and run only by CI.
#[cfg(target_os = "linux")]
mod os {
    use std::fs::{self, File};
    use std::io::Read;
    use std::path::PathBuf;

    use super::{STAT_LIMIT, start_from_stat};
    use crate::procinfo::{ProcError, ProcStart, error_of_io};

    /// See [`crate::procinfo::start_time`].
    pub(crate) fn start_time(pid: u32) -> Result<ProcStart, ProcError> {
        let file = File::open(format!("/proc/{pid}/stat")).map_err(|e| error_of_io(&e))?;
        let mut bytes = Vec::new();
        file.take(STAT_LIMIT as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| error_of_io(&e))?;
        start_from_stat(&bytes)
    }

    /// See [`crate::procinfo::executable`].
    pub(crate) fn executable(pid: u32) -> Result<PathBuf, ProcError> {
        // One liveness check for both facts: a zombie has no `exe` link, and is gone.
        start_time(pid)?;
        let target = match fs::read_link(format!("/proc/{pid}/exe")) {
            Ok(target) => target,
            Err(e) => {
                return match error_of_io(&e) {
                    // The process was alive a moment ago and has no program link: a kernel
                    // thread, which is not gone, or a process that has just exited, which is.
                    ProcError::Gone => start_time(pid).and(Err(ProcError::Unreadable)),
                    other => Err(other),
                };
            }
        };
        // A deleted program reads as `<path> (deleted)`, which does not resolve. It is not a
        // missing process, so this error is not mapped by number.
        fs::canonicalize(target).map_err(|_| ProcError::Unreadable)
    }
}

#[cfg(test)]
mod tests {
    use super::{ProcError, ProcStart, start_from_stat};

    /// The start value of every fixture line unless a test sets another. It differs from the
    /// fields on both sides (111 before, 222222 after), so a miscount by one shows.
    const START: &str = "987654";

    /// A stat line of 52 fields with `comm` as the command name.
    fn line_with(comm: &[u8], state: &str, start: &str) -> Vec<u8> {
        let mut line = b"4242 (".to_vec();
        line.extend_from_slice(comm);
        line.extend_from_slice(
            format!(
                ") {state} 1 4242 4242 0 -1 4194560 1500 0 3 0 17 5 0 0 20 0 1 111 {start} \
                 222222 333 18446744073709551615 4194304 4200000 140737000000000 0 0 0 0 0 0 0 0 \
                 0 17 3 0 0 0 0 0 4210000 4211000 5000000 140737000000100 140737000000200 \
                 140737000000300 140737000000400 0\n"
            )
            .as_bytes(),
        );
        line
    }

    fn line(state: &str, start: &str) -> Vec<u8> {
        line_with(b"nika-test", state, start)
    }

    #[test]
    fn pos_field_22_is_the_start() {
        assert_eq!(start_from_stat(&line("S", START)), Ok(ProcStart(987_654)));
    }

    #[test]
    fn pos_every_live_state_gives_the_start() {
        for state in ["R", "S", "D", "T", "t", "I"] {
            assert_eq!(
                start_from_stat(&line(state, START)),
                Ok(ProcStart(987_654)),
                "state {state}"
            );
        }
    }

    #[test]
    fn pos_a_name_with_spaces_and_parentheses_does_not_shift_the_fields() {
        // The name may hold spaces and `)`; only the last `)` ends it.
        for comm in [&b"a b"[..], b"a) b", b"(x) (y)", b") 1 2 3 (", b"a\nb"] {
            assert_eq!(
                start_from_stat(&line_with(comm, "S", START)),
                Ok(ProcStart(987_654)),
                "comm {comm:?}"
            );
        }
    }

    #[test]
    fn pos_a_name_that_is_not_utf8_is_read() {
        assert_eq!(
            start_from_stat(&line_with(&[0xFF, 0xFE, b' ', 0x80], "S", START)),
            Ok(ProcStart(987_654))
        );
    }

    #[test]
    fn pos_the_name_does_not_stand_for_the_state() {
        // A name that looks like the zombie state is only a name.
        assert_eq!(
            start_from_stat(&line_with(b"Z", "S", START)),
            Ok(ProcStart(987_654))
        );
    }

    #[test]
    fn pos_the_largest_start_is_read() {
        assert_eq!(
            start_from_stat(&line("S", "18446744073709551615")),
            Ok(ProcStart(u64::MAX))
        );
    }

    #[test]
    fn pos_a_line_just_under_the_read_limit_is_read() {
        let mut bytes = line("S", START);
        bytes.resize(4095, b' ');
        assert_eq!(start_from_stat(&bytes), Ok(ProcStart(987_654)));
    }

    #[test]
    fn neg_a_zombie_is_gone() {
        assert_eq!(start_from_stat(&line("Z", START)), Err(ProcError::Gone));
    }

    #[test]
    fn neg_a_dead_process_is_gone() {
        assert_eq!(start_from_stat(&line("X", START)), Err(ProcError::Gone));
    }

    #[test]
    fn neg_a_zombie_named_like_a_live_one_is_gone() {
        assert_eq!(
            start_from_stat(&line_with(b"S) S (S", "Z", START)),
            Err(ProcError::Gone)
        );
    }

    /// Where the start value begins in a fixture line.
    fn start_at(full: &[u8]) -> usize {
        full.windows(START.len())
            .position(|w| w == START.as_bytes())
            .unwrap()
    }

    #[test]
    fn neg_a_line_cut_before_the_start_is_unreadable() {
        let full = line("S", START);
        let at = start_at(&full);
        // Cut right after field 21 and its space, and right after field 21.
        for end in [at, at - 1] {
            assert_eq!(
                start_from_stat(&full[..end]),
                Err(ProcError::Unreadable),
                "cut at {end}"
            );
        }
    }

    #[test]
    fn neg_a_line_cut_inside_the_start_is_unreadable() {
        // "98" would be a valid but wrong start; a cut must not pass as a value. The start
        // counts only when a field follows it.
        let full = line("S", START);
        let at = start_at(&full);
        for end in [at + 1, at + 2, at + START.len(), at + START.len() + 1] {
            assert_eq!(
                start_from_stat(&full[..end]),
                Err(ProcError::Unreadable),
                "cut at {end}"
            );
        }
    }

    #[test]
    fn neg_a_line_with_no_closing_parenthesis_is_unreadable() {
        assert_eq!(
            start_from_stat(b"4242 (nika-test S 1 4242"),
            Err(ProcError::Unreadable)
        );
    }

    #[test]
    fn neg_empty_and_blank_input_is_unreadable() {
        assert_eq!(start_from_stat(b""), Err(ProcError::Unreadable));
        assert_eq!(start_from_stat(b"\n"), Err(ProcError::Unreadable));
        assert_eq!(start_from_stat(b"4242 (x)"), Err(ProcError::Unreadable));
    }

    #[test]
    fn neg_a_state_of_more_than_one_letter_is_unreadable() {
        assert_eq!(
            start_from_stat(&line("SS", START)),
            Err(ProcError::Unreadable)
        );
    }

    #[test]
    fn neg_a_start_that_is_not_a_plain_number_is_unreadable() {
        for start in ["12ab", "-5", "+5", "0x10", "1.5", "\u{663}"] {
            assert_eq!(
                start_from_stat(&line("S", start)),
                Err(ProcError::Unreadable),
                "start {start}"
            );
        }
    }

    #[test]
    fn neg_a_start_beyond_u64_is_unreadable() {
        assert_eq!(
            start_from_stat(&line("S", "18446744073709551616")),
            Err(ProcError::Unreadable)
        );
    }

    #[test]
    fn neg_a_line_that_fills_the_read_limit_is_unreadable() {
        // A real line is far shorter; a read that hit the limit may have been cut.
        let mut bytes = line("S", START);
        bytes.resize(4096, b' ');
        assert_eq!(start_from_stat(&bytes), Err(ProcError::Unreadable));
    }
}
