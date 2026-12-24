//! What fake-claude says about itself: one line per fact, on stdout and in `fake-claude.out`.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Where the lines go.
pub(crate) trait Out {
    /// Records one fact. An error is a line that did not reach the record.
    fn line(&mut self, text: &str) -> io::Result<()>;

    /// Draws on the screen: bytes for stdout that are no fact of the record.
    fn draw(&mut self, bytes: &[u8]);

    /// Says why the program stops. It is no fact of the record: the program's stderr.
    fn complain(&mut self, why: &str);
}

/// The out-file, an echo of it (stdout in the program) and the place for complaints (stderr). The
/// host reads and drops the PTY output, so tests read the file.
pub(crate) struct Report<W: Write, E: Write> {
    file: PathBuf,
    echo: W,
    errors: E,
}

impl<W: Write, E: Write> Report<W, E> {
    /// A report that appends to `file`, which is made on the first line, writes the same lines to
    /// `echo` and its complaints to `errors`.
    pub(crate) fn new(file: PathBuf, echo: W, errors: E) -> Self {
        Self { file, echo, errors }
    }
}

impl<W: Write, E: Write> Out for Report<W, E> {
    /// Appends the line to the file, which is opened for each line so a reader sees every fact at
    /// once, and then echoes it. Only the file's errors count: a closed stdout is no loss.
    fn line(&mut self, text: &str) -> io::Result<()> {
        // One write for the text and its newline, so lines of two writers do not mix.
        let line = format!("{text}\n");
        open(&self.file)?.write_all(line.as_bytes())?;
        let _ = self.echo.write_all(line.as_bytes());
        let _ = self.echo.flush();
        Ok(())
    }

    fn draw(&mut self, bytes: &[u8]) {
        let _ = self.echo.write_all(bytes);
        let _ = self.echo.flush();
    }

    fn complain(&mut self, why: &str) {
        let _ = writeln!(self.errors, "fake-claude: {why}");
        let _ = self.errors.flush();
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
    use std::io;

    use super::{Out, Report};
    use crate::testing::{Closed, Echo, TempDir};

    #[test]
    fn pos_each_line_is_appended_to_a_new_file() {
        let dir = TempDir::new();
        let file = dir.path().join("fake-claude.out");
        let mut report = Report::new(file.clone(), io::sink(), io::sink());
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
        Report::new(file.clone(), io::sink(), io::sink())
            .line("later")
            .unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "earlier\nlater\n");
    }

    #[cfg(unix)]
    #[test]
    fn pos_a_new_file_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new();
        let file = dir.path().join("fake-claude.out");
        Report::new(file.clone(), io::sink(), io::sink())
            .line("x")
            .unwrap();
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn pos_each_line_is_also_written_to_the_echo() {
        let dir = TempDir::new();
        let file = dir.path().join("fake-claude.out");
        let echo = Echo::default();
        let mut report = Report::new(file.clone(), echo.clone(), io::sink());
        report.line("first").unwrap();
        report.line("second é").unwrap();
        assert_eq!(echo.text(), "first\nsecond é\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), echo.text());
    }

    #[test]
    fn neg_a_closed_echo_does_not_lose_the_record() {
        let dir = TempDir::new();
        let file = dir.path().join("fake-claude.out");
        let mut report = Report::new(file.clone(), Closed, io::sink());
        report.line("x").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "x\n");
    }

    #[test]
    fn pos_a_complaint_goes_to_the_errors_with_the_program_name_and_not_to_the_record() {
        let dir = TempDir::new();
        let file = dir.path().join("fake-claude.out");
        let (echo, errors) = (Echo::default(), Echo::default());
        let mut report = Report::new(file.clone(), echo.clone(), errors.clone());
        report.complain("no working folder");
        assert_eq!(errors.text(), "fake-claude: no working folder\n");
        assert_eq!(echo.text(), "");
        assert!(!file.exists());
    }

    #[test]
    fn neg_closed_errors_are_no_failure() {
        let dir = TempDir::new();
        let mut report = Report::new(dir.path().join("fake-claude.out"), io::sink(), Closed);
        report.complain("anything");
    }

    #[test]
    fn neg_nothing_is_echoed_for_a_line_that_did_not_reach_the_file() {
        let dir = TempDir::new();
        let file = dir.path().join("no such folder").join("fake-claude.out");
        let echo = Echo::default();
        assert!(
            Report::new(file, echo.clone(), io::sink())
                .line("x")
                .is_err()
        );
        assert_eq!(echo.text(), "");
    }

    #[test]
    fn neg_a_file_that_cannot_be_opened_is_an_error() {
        let dir = TempDir::new();
        let file = dir.path().join("no such folder").join("fake-claude.out");
        assert!(Report::new(file, io::sink(), io::sink()).line("x").is_err());
    }
}
