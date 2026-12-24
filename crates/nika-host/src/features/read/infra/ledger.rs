//! `<state>/usage/<group>.json`: read through the safe reader, written as a private file of
//! nika's. A file that is missing, refused or does not parse is an empty ledger, which the next
//! refresh builds again from the transcripts. A read that fails otherwise is an error, so that
//! the ledger is not replaced.

use std::path::PathBuf;
use std::{fs, io};

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::view::GroupKey;
use nika_platform::paths::Paths;
use nika_platform::private_fs::{FsError, ensure_private_dir};
use nika_platform::safe_read::read_bounded;
use nika_platform::user::Owner;

use crate::features::read::domain::ledger::{LEDGER_MAX, Ledger, LedgerFiles};
use crate::shared::own_file::write_own_file;
use crate::shared::pipeline::refusal;

/// The ledger files below the state folder of one user.
pub(crate) struct OsLedgers {
    state: PathBuf,
    dir: PathBuf,
    owner: Owner,
}

impl OsLedgers {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Task 5 of E3.3 builds it for the service")
    )]
    pub(crate) fn new(paths: &Paths, owner: Owner) -> Self {
        Self {
            state: paths.state.clone(),
            dir: paths.usage_dir(),
            owner,
        }
    }
}

/// A folder, and no link: on Windows a junction is a reparse point that reads as a folder.
fn is_plain_dir(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return false;
        }
    }
    meta.is_dir()
}

fn file_name(group: &GroupKey) -> String {
    let name = match group {
        GroupKey::Project(key) => key.as_str(),
        GroupKey::General => "general",
    };
    format!("{name}.json")
}

impl LedgerFiles for OsLedgers {
    fn load(&self, group: &GroupKey) -> Result<Ledger, ErrorBody> {
        // The read below refuses a link as the file; a linked folder is refused here. It is
        // looked at once, and one that cannot be looked at may hold a good ledger.
        match fs::symlink_metadata(&self.dir) {
            Ok(meta) if is_plain_dir(&meta) => {}
            Ok(_) => return Ok(Ledger::default()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Ledger::default()),
            Err(_) => return Err(refusal(ErrorCode::Internal)),
        }
        let path = self.dir.join(file_name(group));
        match read_bounded(&path, LEDGER_MAX, &self.owner) {
            Ok(bytes) => Ok(Ledger::parse(&bytes).unwrap_or_default()),
            Err(FsError::Io(io::ErrorKind::NotFound)) => Ok(Ledger::default()),
            Err(FsError::Io(_)) => Err(refusal(ErrorCode::Internal)),
            Err(_) => Ok(Ledger::default()),
        }
    }

    fn save(&self, group: &GroupKey, ledger: &Ledger) -> Result<(), ErrorBody> {
        let bytes = ledger.encode();
        if u64::try_from(bytes.len()).map_or(true, |len| len > LEDGER_MAX) {
            return Err(refusal(ErrorCode::Internal));
        }
        ensure_private_dir(&self.state, &self.owner)
            .and_then(|()| ensure_private_dir(&self.dir, &self.owner))
            .and_then(|()| write_own_file(&self.dir, &file_name(group), &bytes, &self.owner))
            .map_err(|_| refusal(ErrorCode::Internal))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use nika_kernel::ids::{ModelId, ProjectKey, SessionId};
    use nika_kernel::view::GroupKey;
    use nika_platform::paths::Paths;
    use nika_platform::testing::TempDir;
    use nika_platform::user::current_owner;

    use super::*;
    use crate::features::read::domain::ledger::{FileUsage, Tokens, UsageKey};
    use crate::features::read::infra::fake::FakeLedgers;

    /// The folders of a state below a temp folder, and the adapter over them.
    struct Rig {
        _tmp: TempDir,
        paths: Paths,
        files: OsLedgers,
    }

    fn rig() -> Rig {
        let tmp = TempDir::new().unwrap();
        let state = tmp.path().to_path_buf();
        let paths = Paths {
            config: state.join("config"),
            run: state.join("run"),
            state: state.join("nika"),
        };
        let files = OsLedgers::new(&paths, current_owner().unwrap());
        Rig {
            _tmp: tmp,
            paths,
            files,
        }
    }

    fn group() -> GroupKey {
        GroupKey::Project(ProjectKey::parse("2222222222222222").unwrap())
    }

    fn ledger_of(rows: u64, model: &str) -> Ledger {
        let tokens = Tokens {
            input: u64::MAX,
            output: u64::MAX,
            cache_read: u64::MAX,
            cache_write: u64::MAX,
        };
        let model = ModelId::parse(model).unwrap();
        let file = FileUsage {
            size: 7,
            hours: (0..rows).map(|h| ((h, model.clone()), tokens)).collect(),
            ..FileUsage::default()
        };
        let key = UsageKey {
            session: SessionId::parse("11111111-1111-4111-8111-111111111111").unwrap(),
            agent: None,
        };
        Ledger {
            files: [(key, file)].into(),
        }
    }

    fn small() -> Ledger {
        ledger_of(1, "claude-opus-5-6")
    }

    fn loaded(rig: &Rig, group: &GroupKey) -> Ledger {
        rig.files.load(group).unwrap()
    }

    /// The file of the group, with its folder made.
    fn file_of_group(rig: &Rig) -> std::path::PathBuf {
        rig.files.save(&group(), &small()).unwrap();
        rig.paths.usage_dir().join("2222222222222222.json")
    }

    #[test]
    fn pos_ledger_files_are_private_and_named_by_key() {
        let rig = rig();

        rig.files.save(&group(), &small()).unwrap();
        rig.files.save(&GroupKey::General, &small()).unwrap();

        let dir = rig.paths.usage_dir();
        let mut names: Vec<_> = (fs::read_dir(&dir).unwrap())
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["2222222222222222.json", "general.json"]);
        assert_eq!(loaded(&rig, &group()), small());
        assert_eq!(loaded(&rig, &GroupKey::General), small());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode(&dir) & 0o777, 0o700);
            assert_eq!(mode(&dir.join("general.json")) & 0o777, 0o600);
        }
    }

    #[test]
    fn neg_a_bad_ledger_is_empty_not_an_error() {
        let rig = rig();
        assert_eq!(loaded(&rig, &group()), Ledger::default(), "no file");
        let file = file_of_group(&rig);
        let good = fs::read(&file).unwrap();
        let text = String::from_utf8(good.clone()).unwrap();

        for bad in [
            "{".to_owned(),
            text.replacen(r#""v":1"#, r#""v":2"#, 1),
            text.replacen("11111111-1111-4111-8111-111111111111", "x", 1),
            text.replacen(r#""size":7"#, r#""size":-7"#, 1),
            text.replacen(&u64::MAX.to_string(), "-1", 1),
        ] {
            assert_ne!(bad, text);
            fs::write(&file, &bad).unwrap();
            assert_eq!(loaded(&rig, &group()), Ledger::default(), "{bad}");
        }

        // Padded with spaces, so that only the size can refuse it.
        let mut padded = good;
        padded.resize(usize::try_from(LEDGER_MAX).unwrap(), b' ');
        fs::write(&file, &padded).unwrap();
        assert_eq!(loaded(&rig, &group()), small(), "at the cap");
        padded.push(b' ');
        fs::write(&file, &padded).unwrap();
        assert_eq!(loaded(&rig, &group()), Ledger::default(), "over the cap");

        #[cfg(unix)]
        {
            let elsewhere = rig.paths.usage_dir().join("elsewhere");
            fs::write(&elsewhere, text).unwrap();
            fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
            assert_eq!(loaded(&rig, &group()), Ledger::default(), "a link");
        }
    }

    #[cfg(unix)]
    #[test]
    fn neg_a_ledger_behind_a_linked_folder_is_empty() {
        let rig = rig();
        file_of_group(&rig);
        let dir = rig.paths.usage_dir();
        let moved = rig.paths.state.join("moved");
        fs::rename(&dir, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &dir).unwrap();

        assert_eq!(loaded(&rig, &group()), Ledger::default());
    }

    #[cfg(unix)]
    #[test]
    fn neg_a_ledger_that_cannot_be_read_is_an_error_and_stays() {
        use std::os::unix::fs::PermissionsExt;
        let rig = rig();
        let file = file_of_group(&rig);
        let good = fs::read(&file).unwrap();
        let set = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();

        set(0o000);
        let got = rig.files.load(&group());
        set(0o600);

        assert!(got.is_err(), "{got:?}");
        assert_eq!(fs::read(&file).unwrap(), good);
        assert_eq!(loaded(&rig, &group()), small(), "readable again");
    }

    #[cfg(unix)]
    #[test]
    fn neg_a_folder_that_cannot_be_searched_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let rig = rig();
        file_of_group(&rig);
        let state = rig.paths.state.clone();
        let set = |mode| fs::set_permissions(&state, fs::Permissions::from_mode(mode)).unwrap();

        set(0o000);
        let got = rig.files.load(&group());
        set(0o700);

        assert!(got.is_err(), "{got:?}");
    }

    #[test]
    fn neg_a_save_over_a_linked_ledger_is_refused() {
        let rig = rig();
        let file = file_of_group(&rig);
        let target = rig.paths.usage_dir().join("elsewhere");
        fs::write(&target, b"kept").unwrap();
        fs::remove_file(&file).unwrap();
        fs::hard_link(&target, &file).unwrap();
        assert!(rig.files.save(&group(), &small()).is_err(), "a hard link");
        assert_eq!(fs::read(&target).unwrap(), b"kept");

        #[cfg(unix)]
        {
            fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(&target, &file).unwrap();
            assert!(rig.files.save(&group(), &small()).is_err(), "a symlink");
            assert_eq!(fs::read(&target).unwrap(), b"kept");
        }
    }

    #[test]
    fn neg_a_ledger_over_the_cap_is_not_written() {
        let rig = rig();
        let file = file_of_group(&rig);
        let old = fs::read(&file).unwrap();
        let long = format!("claude-{}", "a".repeat(60));
        let big = ledger_of(120_000, &long);
        assert!(u64::try_from(big.encode().len()).unwrap() > LEDGER_MAX);

        assert!(rig.files.save(&group(), &big).is_err());

        assert_eq!(fs::read(&file).unwrap(), old);
    }

    #[test]
    fn pos_the_fake_keeps_each_group_apart() {
        let fake = FakeLedgers::default();

        fake.save(&group(), &small()).unwrap();

        assert_eq!(fake.load(&group()).unwrap(), small());
        assert_eq!(fake.load(&GroupKey::General).unwrap(), Ledger::default());
    }

    #[test]
    fn neg_the_fake_can_fail_a_load() {
        let fake = FakeLedgers::default();
        fake.save(&group(), &small()).unwrap();

        fake.fail_loads(true);
        assert!(fake.load(&group()).is_err());

        fake.fail_loads(false);
        assert_eq!(fake.load(&group()).unwrap(), small(), "kept");
    }
}
