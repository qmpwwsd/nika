//! Linux: the Yama setting, from `/proc/sys/kernel/yama/ptrace_scope`.
//!
//! The parser is a pure function, so it is tested on every OS.

/// The most bytes read from the file; the kernel writes one digit and a newline.
#[cfg(target_os = "linux")]
const LIMIT: u64 = 16;

/// The setting the kernel holds. `None` when there is no Yama or the file cannot be read.
#[cfg(target_os = "linux")]
pub(super) fn ptrace_scope() -> Option<u8> {
    use std::fs::File;
    use std::io::Read;

    let file = File::open("/proc/sys/kernel/yama/ptrace_scope").ok()?;
    let mut bytes = Vec::new();
    file.take(LIMIT).read_to_end(&mut bytes).ok()?;
    scope_from(&bytes)
}

/// The setting from the content of the file, which is one digit and a newline. `None` for
/// anything else.
pub(super) fn scope_from(bytes: &[u8]) -> Option<u8> {
    match bytes.trim_ascii() {
        [digit @ b'0'..=b'9'] => Some(digit - b'0'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::scope_from;

    #[test]
    fn pos_one_digit_is_the_scope() {
        for (bytes, scope) in [
            (&b"0\n"[..], 0),
            (b"1\n", 1),
            (b"2\n", 2),
            (b"3\n", 3),
            (b"1", 1),
        ] {
            assert_eq!(scope_from(bytes), Some(scope), "{bytes:?}");
        }
    }

    #[test]
    fn neg_anything_but_one_digit_is_no_scope() {
        for bytes in [
            &b""[..],
            b"\n",
            b"10\n",
            b"-1\n",
            b"+1\n",
            b"one\n",
            b"1 1\n",
            b"\xff\n",
        ] {
            assert_eq!(scope_from(bytes), None, "{bytes:?}");
        }
    }
}
