//! The report files of spawned agents: `<name>.session` holds the session id, `<name>.md` is the
//! agent's report and `<name>.rc` the exit code of its pane.
//!
//! An agent can write every one of these folders, so no link is followed, only the user's own
//! regular files are read, and of each only the head (rule 9).
//!
//! Over 400 lines: the module and all its cases, which share their fixtures.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nika_kernel::ids::SessionId;
use nika_kernel::text::clean;
use nika_platform::safe_read::{is_real_dir, open_regular};
use nika_platform::user::Owner;

use crate::subagents::{LIST_MAX, first_names, mtime_ms};

/// The bytes read of a `.session` file.
const SESSION_BYTES: usize = 256;
/// The bytes read of a report, where its status line is looked for.
const REPORT_BYTES: usize = 4096;
/// The bytes read of a `.rc` file.
const RC_BYTES: usize = 64;
/// The most characters of a status line.
const STATUS_MAX: usize = 300;
/// The most bytes of a report's name.
const NAME_MAX: usize = 128;
/// The most digits of an exit code.
const RC_DIGITS: usize = 5;
/// The most project folders, and over all projects the most session folders, looked at below the
/// temp root.
const WALK_MAX: usize = 4096;

/// What the files of one spawned agent say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The agent's name, from the name of the `.session` file.
    pub name: String,
    /// The first `STATUS:` line of the report, cleaned.
    pub status: Option<String>,
    /// The exit code of the pane.
    pub rc: Option<i32>,
    /// The report.
    pub file: Option<PathBuf>,
}

/// The reports on disk, one per session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportIndex(BTreeMap<SessionId, Report>);

impl ReportIndex {
    /// The report of `session`.
    #[must_use]
    pub fn get(&self, session: &SessionId) -> Option<&Report> {
        self.0.get(session)
    }
}

/// The report folders that are there: `<temp_root>/*/*/scratchpad/reports`, no link followed on
/// the way, then those of `own`, nika's own, that are folders and no links.
#[must_use]
pub fn report_dirs(temp_root: Option<&Path>, own: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = temp_root.map_or_else(Vec::new, |root| scratchpad_dirs(root, WALK_MAX));
    dirs.extend(own.iter().filter(|dir| is_real_dir(dir)).cloned());
    dirs
}

/// `<root>/<project>/<session>/scratchpad/reports`, each part a real folder. Of the project
/// folders, and of the session folders of all projects together, the first `limit` by name.
fn scratchpad_dirs(root: &Path, limit: usize) -> Vec<PathBuf> {
    let mut sessions_left = limit;
    let mut dirs = Vec::new();
    for project in real_folders(root, limit) {
        if sessions_left == 0 {
            break;
        }
        let sessions = real_folders(&project, sessions_left);
        sessions_left -= sessions.len();
        dirs.extend(sessions.into_iter().filter_map(|session| {
            let scratchpad = session.join("scratchpad");
            let reports = scratchpad.join("reports");
            (is_real_dir(&scratchpad) && is_real_dir(&reports)).then_some(reports)
        }));
    }
    dirs
}

/// The first `limit` folders in `folder`, by name; none when `folder` is no real folder itself.
fn real_folders(folder: &Path, limit: usize) -> Vec<PathBuf> {
    if !is_real_dir(folder) {
        return Vec::new();
    }
    first_names(folder, limit, |name| is_real_dir(&folder.join(name)))
        .iter()
        .map(|name| folder.join(name))
        .collect()
}

/// The reports of `dirs`, only from files `owner` owns. Of two reports of one session the one
/// with the newer `.session` file is kept, and of two as new the one found first: by the order of
/// `dirs`, then by name.
#[must_use]
pub fn index_reports(dirs: &[PathBuf], owner: &Owner) -> ReportIndex {
    let mut newest: BTreeMap<SessionId, (u64, Report)> = BTreeMap::new();
    for dir in dirs.iter().filter(|dir| is_real_dir(dir)) {
        for file in first_names(dir, LIST_MAX, |file| name_of(file).is_some()) {
            let found = name_of(&file).and_then(|name| report_at(dir, name, owner));
            let Some((session, mtime, report)) = found else {
                continue;
            };
            if newest.get(&session).is_none_or(|(kept, _)| mtime > *kept) {
                newest.insert(session, (mtime, report));
            }
        }
    }
    ReportIndex(
        newest
            .into_iter()
            .map(|(session, (_, report))| (session, report))
            .collect(),
    )
}

/// The name in `<name>.session`: `[a-z0-9][a-z0-9._-]{0,127}`.
fn name_of(file: &str) -> Option<&str> {
    let name = file.strip_suffix(".session")?;
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let rest = |b: u8| plain(b) || matches!(b, b'.' | b'_' | b'-');
    let good =
        name.len() <= NAME_MAX && name.bytes().next().is_some_and(plain) && name.bytes().all(rest);
    good.then_some(name)
}

/// The report `name` of `dir`, its session and the time of its `.session` file.
fn report_at(dir: &Path, name: &str, owner: &Owner) -> Option<(SessionId, u64, Report)> {
    let session_file = dir.join(format!("{name}.session"));
    let text = head(&session_file, SESSION_BYTES, owner)?;
    let session = SessionId::parse(text.trim()).ok()?;
    let mtime = mtime_ms(&fs::symlink_metadata(&session_file).ok()?);
    let file = dir.join(format!("{name}.md"));
    let body = head(&file, REPORT_BYTES, owner);
    let report = Report {
        name: name.to_owned(),
        status: body.as_deref().and_then(status_of),
        rc: head(&dir.join(format!("{name}.rc")), RC_BYTES, owner)
            .and_then(|text| rc_of(text.trim())),
        file: body.is_some().then_some(file),
    };
    Some((session, mtime, report))
}

/// The first `max` bytes of the file at `path` as text; a character the cut splits is replaced.
fn head(path: &Path, max: usize, owner: &Owner) -> Option<String> {
    let bytes = open_regular(path, owner).ok()?.read_at(0, max).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The first line of `report` that starts with `STATUS:`.
fn status_of(report: &str) -> Option<String> {
    let line = report
        .split('\n')
        .find(|line| line.starts_with("STATUS:"))?;
    clean(line, STATUS_MAX)
}

/// `-?[0-9]{1,5}` as a number.
fn rc_of(text: &str) -> Option<i32> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let good =
        (1..=RC_DIGITS).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    good.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, UNIX_EPOCH};

    use nika_kernel::ids::SessionId;
    use nika_platform::testing::TempDir;
    use nika_platform::user::{Owner, current_owner};

    use super::{Report, ReportIndex, WALK_MAX, index_reports, report_dirs, scratchpad_dirs};
    use crate::subagents::LIST_MAX;
    use crate::testing::{S1, S2, S3};

    fn me() -> Owner {
        current_owner().unwrap()
    }

    fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn index(dir: &Path) -> ReportIndex {
        index_reports(&[dir.to_path_buf()], &me())
    }

    fn id(text: &str) -> SessionId {
        SessionId::parse(text).unwrap()
    }

    fn of<'a>(index: &'a ReportIndex, session: &str) -> Option<&'a Report> {
        index.get(&id(session))
    }

    fn written_at(path: &Path, ms: u64) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    }

    #[test]
    fn pos_a_report_is_found_by_its_session() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        write(dir, "demo.session", &format!("{S1}\n"));
        let md = write(dir, "demo.md", "x\nSTATUS: DONE fine\n");
        write(dir, "demo.rc", "0\n");

        let found = index(dir);

        assert_eq!(
            of(&found, S1),
            Some(&Report {
                name: "demo".to_owned(),
                status: Some("STATUS: DONE fine".to_owned()),
                rc: Some(0),
                file: Some(md),
            })
        );
        assert_eq!(of(&found, S2), None);
    }

    #[test]
    fn pos_a_report_without_its_other_files_or_its_status_line() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        write(dir, "bare.session", S1);
        write(dir, "quiet.session", S2);
        let md = write(dir, "quiet.md", " STATUS: indented\nstatus: lower\n");

        let found = index(dir);

        let bare = of(&found, S1).unwrap();
        assert_eq!(
            (bare.status.as_deref(), bare.rc, &bare.file),
            (None, None, &None)
        );
        let quiet = of(&found, S2).unwrap();
        assert_eq!((quiet.status.as_deref(), &quiet.file), (None, &Some(md)));
    }

    #[test]
    fn pos_the_status_is_cleaned_and_cut_and_read_from_the_first_4096_bytes() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        write(dir, "long.session", S1);
        // The last `é` of the line straddles byte 4096.
        let line = format!("STATUS: {}", "é".repeat(2100));
        write(dir, "long.md", &format!("{line}\n"));
        write(dir, "late.session", S2);
        write(
            dir,
            "late.md",
            &format!("{}\nSTATUS: late\n", "a".repeat(4096)),
        );
        write(dir, "esc.session", S3);
        write(
            dir,
            "esc.md",
            "STATUS: \u{1b}[1mDONE\u{1b}[0m\u{202e}  now\r\n",
        );

        let found = index(dir);

        let long = format!("STATUS: {}", "é".repeat(292));
        assert_eq!(
            of(&found, S1).unwrap().status.as_deref(),
            Some(long.as_str())
        );
        let late = of(&found, S2).unwrap();
        assert_eq!(late.status, None);
        assert!(late.file.is_some());
        assert_eq!(
            of(&found, S3).unwrap().status.as_deref(),
            Some("STATUS: DONE now")
        );
    }

    #[test]
    fn neg_reports_without_a_uuid_with_a_bad_name_or_a_bad_rc() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        write(dir, "nope.session", "nope");
        write(dir, "Bad.session", S1);
        write(dir, "-bad.session", S1);
        write(dir, ".session", S1);
        write(dir, "a b.session", S1);
        write(dir, &format!("{}.session", "a".repeat(129)), S1);
        write(dir, "other.sessions", S1);
        assert_eq!(index(dir), ReportIndex::default());

        let longest = "a".repeat(128);
        write(dir, &format!("{longest}.session"), S1);
        assert_eq!(of(&index(dir), S1).unwrap().name, longest);

        write(dir, "0.a_b-c.session", S2);
        for (rc, expected) in [
            ("abc", None),
            ("123456", None),
            ("+5", None),
            ("-", None),
            ("", None),
            ("1 2", None),
            ("-99999", Some(-99_999)),
            (" 7\n", Some(7)),
        ] {
            write(dir, "0.a_b-c.rc", rc);
            let found = index(dir);
            let report = of(&found, S2).expect("the report stays");
            assert_eq!(report.rc, expected, "{rc:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn neg_linked_report_files_are_not_read() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new().unwrap();
        let outside = tmp.path().join("outside");
        let dir = tmp.path().join("reports");
        let session = write(&outside, "session", S1);
        let md = write(&outside, "md", "STATUS: DONE\n");
        let rc = write(&outside, "rc", "0");
        fs::create_dir_all(&dir).unwrap();
        symlink(&session, dir.join("linked.session")).unwrap();
        assert_eq!(index(&dir), ReportIndex::default());

        write(&dir, "demo.session", S2);
        symlink(&md, dir.join("demo.md")).unwrap();
        symlink(&rc, dir.join("demo.rc")).unwrap();
        let found = index(&dir);
        let report = of(&found, S2).unwrap();
        assert_eq!(
            (report.status.as_deref(), report.rc, &report.file),
            (None, None, &None)
        );

        // A linked report folder is not listed.
        symlink(&dir, tmp.path().join("link")).unwrap();
        assert_eq!(index(&tmp.path().join("link")), ReportIndex::default());
    }

    #[test]
    fn pos_of_two_reports_of_one_session_the_newer_session_file_wins() {
        for (older, newer) in [("aaa", "bbb"), ("bbb", "aaa")] {
            let tmp = TempDir::new().unwrap();
            let (one, two) = (tmp.path().join("one"), tmp.path().join("two"));
            let old = write(&one, &format!("{older}.session"), S1);
            let new = write(&two, &format!("{newer}.session"), S1);
            written_at(&old, 1_000);
            written_at(&new, 2_000);
            for dirs in [[one.clone(), two.clone()], [two.clone(), one.clone()]] {
                let found = index_reports(&dirs, &me());
                assert_eq!(of(&found, S1).unwrap().name, newer);
            }
        }
        // Of two written at the same time the first by name stays.
        let tmp = TempDir::new().unwrap();
        for name in ["bbb.session", "aaa.session"] {
            written_at(&write(tmp.path(), name, S1), 1_000);
        }
        assert_eq!(of(&index(tmp.path()), S1).unwrap().name, "aaa");
    }

    #[test]
    fn neg_only_the_first_session_files_by_name_are_read() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        let session = |n: u16| SessionId::from_random(u128::from(n).to_be_bytes());
        for n in 0..=1024 {
            write(dir, &format!("{n:04}.session"), session(n).as_str());
        }
        let found = index(dir);
        assert_eq!(LIST_MAX, 1024);
        assert_eq!(found.get(&session(0)).unwrap().name, "0000");
        assert_eq!(found.get(&session(1023)).unwrap().name, "1023");
        assert_eq!(found.get(&session(1024)), None);
    }

    #[test]
    fn pos_report_dirs_are_the_scratchpads_and_nikas_own() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("root");
        let scratch = root.join("a/b/scratchpad/reports");
        let own = tmp.path().join("own/reports");
        fs::create_dir_all(&scratch).unwrap();
        fs::create_dir_all(&own).unwrap();
        // A link in place of `scratchpad` or of `reports`.
        #[cfg(unix)]
        for part in ["a/b/scratchpad", "a/b/scratchpad/reports"] {
            let (path, moved) = (root.join(part), tmp.path().join("moved"));
            fs::rename(&path, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, &path).unwrap();
            assert_eq!(
                report_dirs(Some(&root), &[]),
                Vec::<PathBuf>::new(),
                "{part}"
            );
            fs::remove_file(&path).unwrap();
            fs::rename(&moved, &path).unwrap();
        }
        fs::create_dir_all(root.join("a/empty/scratchpad")).unwrap();
        write(&root.join("a/c/scratchpad"), "reports", "a file");
        let asked = [own.clone(), tmp.path().join("missing")];
        let only_own = std::slice::from_ref(&own);

        assert_eq!(
            report_dirs(Some(&root), &asked),
            [scratch.clone(), own.clone()]
        );
        assert_eq!(report_dirs(None, &asked), only_own);
        assert_eq!(
            report_dirs(Some(&tmp.path().join("nope")), &asked),
            only_own
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            let none = Vec::<PathBuf>::new();
            // A link in place of the temp root, while everything below it is real.
            symlink(&root, tmp.path().join("root-link")).unwrap();
            assert_eq!(report_dirs(Some(&tmp.path().join("root-link")), &[]), none);

            // A link in place of `b`, of a project folder or of an own folder.
            fs::rename(root.join("a/b"), tmp.path().join("b")).unwrap();
            symlink(tmp.path().join("b"), root.join("a/b")).unwrap();
            assert_eq!(report_dirs(Some(&root), &asked), only_own);

            fs::remove_file(root.join("a/b")).unwrap();
            fs::rename(tmp.path().join("b"), root.join("a/b")).unwrap();
            assert_eq!(report_dirs(Some(&root), &[]), [scratch]);
            fs::rename(root.join("a"), tmp.path().join("a")).unwrap();
            symlink(tmp.path().join("a"), root.join("a")).unwrap();
            assert_eq!(report_dirs(Some(&root), &[]), none);
            symlink(&own, tmp.path().join("own-link")).unwrap();
            assert_eq!(report_dirs(None, &[tmp.path().join("own-link")]), none);
        }
    }

    #[test]
    fn neg_only_the_first_session_folders_by_name_are_looked_at() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        let reports = |session: &str| root.join(session).join("scratchpad/reports");
        for session in ["b/s2", "b/s1", "a/s2"] {
            fs::create_dir_all(reports(session)).unwrap();
        }
        // A folder without reports counts, a file does not.
        fs::create_dir_all(root.join("a/s1")).unwrap();
        write(&root.join("a"), "s0", "");

        assert_eq!(WALK_MAX, 4096);
        assert_eq!(scratchpad_dirs(root, 3), [reports("a/s2"), reports("b/s1")]);
    }

    #[test]
    fn neg_only_the_first_project_folders_by_name_are_looked_at() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        let reports = root.join("c/s/scratchpad/reports");
        fs::create_dir_all(&reports).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        fs::create_dir_all(root.join("a")).unwrap();
        // A file is no project folder.
        write(root, "0", "");

        assert_eq!(scratchpad_dirs(root, 2), Vec::<PathBuf>::new());
        assert_eq!(scratchpad_dirs(root, 3), [reports]);
    }

    #[test]
    fn neg_missing_folders_and_files_are_no_report_dirs() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("root");
        write(&root, "stray", "");
        write(&root.join("a"), "stray", "");
        let file = write(tmp.path(), "file", "");
        let asked = [tmp.path().join("missing"), file.clone()];
        let none = Vec::<PathBuf>::new();

        assert_eq!(report_dirs(Some(&root), &asked), none);
        assert_eq!(report_dirs(Some(&file), &[]), none);
    }
}
