//! How a scan reads the file: its end, its resume point, its budget and a line that is too long.

use std::fs::{self, OpenOptions};
use std::io::Write;

use nika_platform::private_fs::FsError;

use super::*;

const MIB: u64 = 1_048_576;
/// The most bytes of a line that is read, its newline included.
const LINE_MAX: usize = 16_777_216;

fn append(path: &Path, bytes: &[u8]) {
    let mut file = OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(bytes).unwrap();
}

fn len(bytes: &[u8]) -> u64 {
    bytes.len() as u64
}

/// An assistant line of `input` tokens that is `size` bytes long, its newline included.
fn sized(input: u64, size: usize) -> Vec<u8> {
    let bytes = text(&[assistant(SONNET, [input, 2, 3, 4])]);
    let padded = "x".repeat(size - bytes.len() + "secret-word".len());
    let bytes = String::from_utf8(bytes)
        .unwrap()
        .replace("secret-word", &padded)
        .into_bytes();
    assert_eq!(bytes.len(), size);
    bytes
}

/// The input counts of all scans of `path` until one is done, and how many scans there were.
fn until_done(path: &Path, budget: u64) -> (Vec<u64>, u32) {
    let (mut inputs, mut from) = (Vec::new(), Resume::default());
    for scans in 1..=100 {
        let (found, scan) = read_from(path, &from, budget);
        inputs.extend(numbers(&found));
        if scan.done {
            return (inputs, scans);
        }
        assert!(scan.read > 0, "a scan moves on");
        from = scan.resume;
    }
    panic!("not done after 100 scans");
}

#[test]
fn neg_a_half_written_last_line_waits_for_the_next_read() {
    let fixture = ClaudeFixture::new();
    let whole = text(&[assistant(SONNET, [1, 2, 3, 4])]);
    let next = text(&[assistant(SONNET, [5, 2, 3, 4])]);
    let (half, rest) = next.split_at(next.len() / 2);
    let path = fixture.raw("t.jsonl", &[&whole, half].concat());

    let (found, scan) = read_from(&path, &Resume::default(), u64::MAX);
    assert_eq!(found.len(), 1);
    assert_eq!((scan.resume.offset, scan.read), (len(&whole), len(&whole)));
    assert!(scan.done);

    append(&path, rest);
    let (found, scan) = read_from(&path, &scan.resume, u64::MAX);
    assert_eq!(numbers(&found), [5]);
    assert_eq!(scan.resume.offset, len(&whole) + len(&next));
}

#[test]
fn pos_a_scan_resumes_where_it_ended() {
    let fixture = ClaudeFixture::new();
    let first = text(&[assistant(SONNET, [1, 2, 3, 4]), user()]);
    let path = fixture.raw("t.jsonl", &first);
    let (_, scan) = read_from(&path, &Resume::default(), u64::MAX);
    assert_eq!(scan.read, len(&first));

    let more = text(&[
        assistant(SONNET, [5, 2, 3, 4]),
        assistant(SONNET, [6, 2, 3, 4]),
    ]);
    append(&path, &more);
    let (found, scan) = read_from(&path, &scan.resume, u64::MAX);
    assert_eq!(numbers(&found), [5, 6]);
    assert_eq!(scan.read, len(&more));
    assert_eq!(scan.resume.offset, len(&first) + len(&more));
}

#[test]
fn pos_a_repeat_after_the_resume_point_does_not_count() {
    let fixture = ClaudeFixture::new();
    let path = fixture.raw("t.jsonl", &text(&[of("msg_x", 1)]));
    let (_, first) = read_from(&path, &Resume::default(), u64::MAX);

    // A scan without an assistant line keeps the last one.
    append(&path, &text(&[user()]));
    let (found, second) = read_from(&path, &first.resume, u64::MAX);
    assert_eq!(found, []);
    assert_eq!(second.resume.last, first.resume.last);

    append(&path, &text(&[of("msg_x", 1), of("msg_x", 1)]));
    let (found, third) = read_from(&path, &second.resume, u64::MAX);
    assert_eq!(found, []);
    assert_eq!(third.resume.last, first.resume.last);
}

#[test]
fn neg_a_message_that_grows_after_the_resume_point_counts_again() {
    let fixture = ClaudeFixture::new();
    let path = fixture.raw("t.jsonl", &text(&[of("msg_x", 1)]));
    let (_, first) = read_from(&path, &Resume::default(), u64::MAX);
    append(&path, &text(&[of("msg_x", 1), of("msg_x", 8)]));
    let (found, _) = read_from(&path, &first.resume, u64::MAX);
    assert_eq!(numbers(&found), [8]);
}

#[test]
fn pos_the_budget_stops_at_a_line() {
    let fixture = ClaudeFixture::new();
    // 3 MiB of lines that do not divide a window.
    let bytes: Vec<u8> = (1..=300).flat_map(|at| sized(at, 10_487)).collect();
    let path = fixture.raw("t.jsonl", &bytes);

    let (found, scan) = read_from(&path, &Resume::default(), MIB);
    assert!(!scan.done);
    assert_eq!((found.len(), scan.read), (99, 99 * 10_487));
    assert_eq!(scan.resume.offset, scan.read);

    let (inputs, scans) = until_done(&path, MIB);
    assert_eq!(inputs, (1..=300).collect::<Vec<_>>());
    assert_eq!(scans, 4);
    assert_eq!(until_done(&path, u64::MAX), (inputs, 1));
}

#[test]
fn neg_a_line_over_16_mib_is_skipped_and_the_next_one_counts() {
    let fixture = ClaudeFixture::new();
    let mut bytes = sized(1, LINE_MAX + 1);
    bytes.extend(sized(2, LINE_MAX));
    bytes.extend(sized(3, 1000));
    let path = fixture.raw("t.jsonl", &bytes);

    assert_eq!(until_done(&path, u64::MAX), (vec![2, 3], 1));
    // A budget smaller than one line still moves on, one line at a time.
    assert_eq!(until_done(&path, 100), (vec![2, 3], 3));
}

#[test]
fn neg_a_linked_file_is_refused() {
    let fixture = ClaudeFixture::new();
    let path = fixture.raw("t.jsonl", &text(&[of("msg_x", 1)]));
    let refused = |path: &Path| {
        scan(path, &owner(), &Resume::default(), u64::MAX, &mut |_| {
            panic!("nothing is read")
        })
        .unwrap_err()
    };
    #[cfg(unix)]
    {
        let link = fixture.root().join("soft.jsonl");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert_eq!(refused(&link), FsError::Link);
    }
    let second = fixture.root().join("hard.jsonl");
    fs::hard_link(&path, &second).unwrap();
    assert_eq!(refused(&second), FsError::NotRegular);
}
