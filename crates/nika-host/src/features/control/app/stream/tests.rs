use nika_kernel::stream::{Down, END_EXITED, END_UNAVAILABLE};

use super::{end_reason, outs};
use crate::features::sessions::{CHUNK_MAX, EndReason};

#[test]
fn pos_output_goes_out_in_frames_of_at_most_a_chunk() {
    for (length, frames) in [
        (0, 0),
        (1, 1),
        (CHUNK_MAX, 1),
        (CHUNK_MAX + 1, 2),
        (3 * CHUNK_MAX, 3),
    ] {
        let bytes: Vec<u8> = (0..length).map(|n| n.to_le_bytes()[0]).collect();
        let mut joined = Vec::new();
        let mut count = 0;
        for frame in outs(&bytes) {
            let Down::Out { data } = frame else {
                panic!("not an out frame");
            };
            assert!(!data.is_empty() && data.len() <= CHUNK_MAX);
            joined.extend(data);
            count += 1;
        }
        assert_eq!((joined, count), (bytes, frames), "{length}");
    }
}

#[test]
fn pos_each_end_of_a_viewer_has_its_reason() {
    assert_eq!(end_reason(EndReason::Exited), END_EXITED);
    assert_eq!(end_reason(EndReason::Unavailable), END_UNAVAILABLE);
}
