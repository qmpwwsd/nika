//! Tests of the safe reads: a link, a second hard link, a pipe, a folder, another owner and, on
//! Windows, a junction, an alternate stream and a reserved name are refused.

use std::fs;

use super::{is_real_dir, open_regular, read_bounded};
use crate::private_fs::FsError;
use crate::private_fs::tests::{link_to_dir, link_to_file, me, not_me};
use crate::testing::TempDir;

/// A temp folder holding `f` with `content`.
fn folder_with(content: &[u8]) -> (TempDir, std::path::PathBuf) {
    let tmp = TempDir::new().unwrap();
    let file = tmp.path().join("f");
    fs::write(&file, content).unwrap();
    (tmp, file)
}

#[test]
fn pos_read_bounded_reads_a_regular_file() {
    let (_tmp, f) = folder_with(b"hello");
    assert_eq!(read_bounded(&f, 5, &me()), Ok(b"hello".to_vec()));
}

#[test]
fn neg_read_bounded_over_max_is_too_large() {
    let (_tmp, f) = folder_with(b"hello!");
    assert_eq!(read_bounded(&f, 5, &me()), Err(FsError::TooLarge));
}

#[test]
fn pos_read_at_reads_a_window() {
    let (_tmp, f) = folder_with(b"0123456789");
    let mut file = open_regular(&f, &me()).unwrap();
    assert_eq!(file.len(), 10);
    assert!(!file.is_empty());
    assert_eq!(file.read_at(3, 4), Ok(b"3456".to_vec()));
    assert_eq!(file.read_at(8, 4), Ok(b"89".to_vec()));
    assert_eq!(file.read_at(20, 4), Ok(Vec::new()));
}

#[test]
fn pos_read_all_reads_from_the_start_after_a_window() {
    let (_tmp, f) = folder_with(b"0123456789");
    let mut file = open_regular(&f, &me()).unwrap();
    assert_eq!(file.read_at(6, 2), Ok(b"67".to_vec()));
    assert_eq!(file.read_all(10), Ok(b"0123456789".to_vec()));
}

#[test]
fn neg_read_all_of_a_larger_file_is_too_large() {
    let (_tmp, f) = folder_with(b"hello!");
    let mut file = open_regular(&f, &me()).unwrap();
    assert_eq!(file.read_all(5), Err(FsError::TooLarge));
}

#[test]
fn neg_read_all_of_a_file_that_grew_after_the_check_is_too_large() {
    let (_tmp, f) = folder_with(b"hello");
    let mut file = open_regular(&f, &me()).unwrap();
    fs::write(&f, b"hello world").unwrap();
    assert_eq!(file.read_all(5), Err(FsError::TooLarge));
}

#[test]
fn neg_read_refuses_a_link() {
    let (tmp, f) = folder_with(b"hello");
    let link = tmp.path().join("link");
    link_to_file(&f, &link);
    let dangling = tmp.path().join("dangling");
    link_to_file(&tmp.path().join("missing"), &dangling);
    for path in [link, dangling] {
        assert_eq!(read_bounded(&path, 64, &me()), Err(FsError::Link));
    }
}

#[test]
fn neg_read_refuses_a_hard_link() {
    let (tmp, a) = folder_with(b"secret");
    let b = tmp.path().join("b");
    fs::hard_link(&a, &b).unwrap();
    for path in [&a, &b] {
        assert_eq!(read_bounded(path, 64, &me()), Err(FsError::NotRegular));
    }
    assert_eq!(fs::read(&a).unwrap(), b"secret");
}

#[test]
fn neg_read_refuses_a_folder() {
    let tmp = TempDir::new().unwrap();
    assert_eq!(
        open_regular(tmp.path(), &me()).err(),
        Some(FsError::NotRegular)
    );
}

#[test]
fn neg_read_of_another_owner() {
    let (_tmp, f) = folder_with(b"hello");
    assert_eq!(read_bounded(&f, 64, &not_me()), Err(FsError::ForeignOwner));
}

#[cfg(unix)]
#[test]
fn neg_read_refuses_a_fifo_without_blocking() {
    use std::sync::mpsc;
    use std::time::Duration;

    let tmp = TempDir::new().unwrap();
    let fifo = tmp.path().join("fifo");
    crate::private_fs::tests::make_fifo(&fifo);
    let (done, answer) = mpsc::channel();
    let path = fifo.clone();
    std::thread::spawn(move || done.send(read_bounded(&path, 64, &me())));
    assert_eq!(
        answer.recv_timeout(Duration::from_secs(2)),
        Ok(Err(FsError::NotRegular))
    );
}

#[test]
fn pos_is_real_dir() {
    let tmp = TempDir::new().unwrap();
    assert!(is_real_dir(tmp.path()));
}

/// `path` with a separator at its end.
fn with_separator(path: &std::path::Path) -> std::path::PathBuf {
    let mut text = path.as_os_str().to_owned();
    text.push(std::path::MAIN_SEPARATOR_STR);
    text.into()
}

#[test]
fn pos_a_folder_that_ends_in_a_separator_is_a_folder() {
    let tmp = TempDir::new().unwrap();
    assert!(is_real_dir(&with_separator(tmp.path())));
}

#[test]
fn neg_a_link_that_ends_in_a_separator_is_the_folder_on_unix_and_the_link_on_windows() {
    let tmp = TempDir::new().unwrap();
    let folder = tmp.path().join("folder");
    fs::create_dir(&folder).unwrap();
    let link = tmp.path().join("link");
    link_to_dir(&folder, &link);
    assert_eq!(is_real_dir(&with_separator(&link)), cfg!(unix));
}

#[test]
fn neg_a_file_with_a_separator_is_no_folder() {
    let (_tmp, file) = folder_with(b"x");
    assert!(!is_real_dir(&with_separator(&file)));
}

#[test]
fn neg_is_real_dir_is_false_for_a_link_a_file_and_a_missing_path() {
    let (tmp, f) = folder_with(b"x");
    let link = tmp.path().join("link");
    link_to_dir(tmp.path(), &link);
    assert!(!is_real_dir(&link));
    assert!(!is_real_dir(&f));
    assert!(!is_real_dir(&tmp.path().join("missing")));
}

#[cfg(windows)]
mod windows_only {
    use std::fs;
    use std::os::windows::fs::MetadataExt;

    use ::windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    use super::super::{is_real_dir, open_regular, read_bounded};
    use crate::private_fs::FsError;
    use crate::private_fs::tests::me;
    use crate::testing::TempDir;
    use crate::testing::windows::make_junction;

    /// A temp folder with a junction `j` to the folder `target`, which holds `t.txt`.
    fn junction() -> (TempDir, std::path::PathBuf) {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("t.txt"), b"x").unwrap();
        let link = tmp.path().join("j");
        make_junction(&link, &target).unwrap();
        (tmp, link)
    }

    #[test]
    fn pos_make_junction_self_test() {
        let (_tmp, link) = junction();
        let attributes = fs::symlink_metadata(&link).unwrap().file_attributes();
        assert_ne!(attributes & FILE_ATTRIBUTE_REPARSE_POINT.0, 0);
        let names: Vec<_> = fs::read_dir(&link)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["t.txt"]);
    }

    #[test]
    fn neg_read_refuses_a_junction() {
        let (_tmp, link) = junction();
        assert!(!is_real_dir(&link));
        assert_eq!(open_regular(&link, &me()).err(), Some(FsError::Link));
    }

    #[test]
    fn neg_read_refuses_an_alternate_stream_path() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("f.txt");
        fs::write(&file, b"x").unwrap();
        let stream = tmp.path().join("f.txt:hidden");
        fs::write(&stream, b"x").unwrap();
        assert_eq!(read_bounded(&stream, 64, &me()), Err(FsError::BadName));
    }

    #[test]
    fn neg_read_refuses_a_reserved_name() {
        let tmp = TempDir::new().unwrap();
        assert_eq!(
            read_bounded(&tmp.path().join("NUL.txt"), 64, &me()),
            Err(FsError::BadName)
        );
    }
}
