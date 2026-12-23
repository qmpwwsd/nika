//! A window of a JSON Lines file as the objects its lines hold.

use serde_json::{Map, Value};

/// One object per line of `bytes`. A blank line, a line that is no JSON object and one nested
/// deeper than the parser goes are skipped. `cut_start` drops the first line and `cut_end` the
/// last, for a window that starts or ends inside the file.
pub(crate) fn objects(bytes: &[u8], cut_start: bool, cut_end: bool) -> Vec<Map<String, Value>> {
    let mut lines = bytes.split(|&byte| byte == b'\n');
    if cut_start {
        lines.next();
    }
    if cut_end {
        lines.next_back();
    }
    lines
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}
