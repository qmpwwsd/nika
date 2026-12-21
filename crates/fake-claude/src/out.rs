//! What fake-claude says about itself: one line per fact, on stdout and in `fake-claude.out`.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Where the lines go.
pub(crate) trait Out {
    /// Records one fact. An error is a line that did not reach the record.
    fn line(&mut self, text: &str) -> io::Result<()>;
}

/// The lines of tests: kept in order.
#[cfg(test)]
impl Out for Vec<String> {
    fn line(&mut self, text: &str) -> io::Result<()> {
        self.push(text.to_owned());
        Ok(())
    }
}

/// Stdout and the out-file. The host reads and drops the PTY output, so tests read the file.
pub(crate) struct Report {
    file: PathBuf,
}

impl Report {
    /// A report that appends to `file`, which is made on the first line.
    pub(crate) fn new(file: PathBuf) -> Self {
        Self { file }
    }
}

impl Out for Report {
    /// Appends the line to the file, which is opened for each line so a reader sees every fact at
    /// once, and prints it. Only the file's errors count: a closed stdout is no loss.
    fn line(&mut self, text: &str) -> io::Result<()> {
        // One write for the text and its newline, so lines of two writers do not mix.
        open(&self.file)?.write_all(format!("{text}\n").as_bytes())?;
        let _ = writeln!(io::stdout(), "{text}");
        Ok(())
    }
}

/// The file, created if it is not there, for appending; private to the user on Unix.
fn open(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{Out, Report};
    use crate::testing::TempDir;

    #[test]
    fn pos_each_line_is_appended_to_a_new_file() {
        let dir = TempDir::new();
        let file = dir.path().join("fake-claude.out");
        let mut report = Report::new(file.clone());
        report.line("first").unwrap();
        // A reader sees the first line before the second is written.
        assert_eq!(fs::read_to_string(&file).unwrap(), "first\n");
        report.line("second \"quoted\" é").unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "first\nsecond \"quoted\" é\n"
        );
    }

    #[test]
    fn pos_an_existing_file_is_appended_to_not_truncated() {
        let dir = TempDir::new();
        let file = dir.path().join("fake-claude.out");
        fs::write(&file, "earlier\n").unwrap();
        Report::new(file.clone()).line("later").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "earlier\nlater\n");
    }

    #[cfg(unix)]
    #[test]
    fn pos_a_new_file_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let file = dir.path().join("fake-claude.out");
        Report::new(file.clone()).line("x").unwrap();
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn neg_a_file_that_cannot_be_opened_is_an_error() {
        let dir = TempDir::new();
        let file = dir.path().join("no such folder").join("fake-claude.out");
        assert!(Report::new(file).line("x").is_err());
    }
}
