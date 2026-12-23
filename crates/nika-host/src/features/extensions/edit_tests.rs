//! Tests of `skills.preview` and `skills.apply`, over a real project folder and the real
//! adapter with hooks between its steps. The write of an apply is in `apply`, the diff and the
//! size of a preview in `diffs`, what is refused in `refusals`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nika_claude::dirs::ClaudeDir;
use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::ProjectKey;
use nika_kernel::ops::OpName;
use nika_platform::user::current_owner;
use serde_json::{Value, json};

use super::api::register;
use super::app::ExtensionsService;
use super::infra::claude::ClaudeLibrary;
use super::infra::fake::{HookedFiles, HookedLibrary};
use super::infra::project_files::OsProjectFiles;
use super::tests::{Setup, call, error};
use crate::shared::clock::FakeClock;
use crate::shared::optable::OpTable;

mod apply;
mod diffs;
mod failed_writes;
mod refusals;

/// The file of the skill `demo`, as answers name it.
const FILE: &str = ".claude/skills/demo/SKILL.md";
/// Its text before an edit.
const OLD: &str = "---\ndescription: demo\n---\none\ntwo\nthree\n";
/// Its text after an edit.
const NEW: &str = "---\ndescription: demo\n---\none\n2\nthree\n";

/// A listed project with the skill `demo`, and the ops over it.
struct Rig {
    setup: Setup,
    key: ProjectKey,
    root: PathBuf,
    clock: Arc<FakeClock>,
    files: Arc<HookedFiles>,
    library: Arc<HookedLibrary>,
    table: OpTable,
}

impl Rig {
    fn new() -> Self {
        let setup = Setup::new();
        let (key, root) = setup.project();
        let clock = Arc::new(FakeClock::new());
        let files = Arc::new(HookedFiles::new(OsProjectFiles::new(
            setup.dir.paths.clone(),
            current_owner().unwrap(),
            clock.clone(),
        )));
        let library = ClaudeLibrary::new(ClaudeDir::at(setup.claude()), current_owner().unwrap());
        let library = Arc::new(HookedLibrary::new(library));
        let service = ExtensionsService::new(
            library.clone(),
            Arc::clone(&setup.projects),
            Arc::clone(&setup.settings),
            files.clone(),
        );
        let table = register(OpTable::new(), &Arc::new(service));
        let rig = Self {
            setup,
            key,
            root,
            clock,
            files,
            library,
            table,
        };
        rig.put(OLD.as_bytes());
        rig
    }

    fn path(&self) -> PathBuf {
        self.root.join(FILE)
    }

    /// Puts `bytes` in the skill's file, as an editor would.
    fn put(&self, bytes: &[u8]) {
        let path = self.path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn on_disk(&self) -> Vec<u8> {
        fs::read(self.path()).unwrap()
    }

    fn preview(&self, text: &str) -> Result<Value, ErrorBody> {
        let args = json!({"project": self.key, "name": "demo", "text": text});
        call(&self.table, OpName::SkillsPreview, args)
    }

    fn apply(&self, text: &str, hash: &str) -> Result<Value, ErrorBody> {
        let args = json!({"project": self.key, "name": "demo", "text": text, "hash": hash});
        call(&self.table, OpName::SkillsApply, args)
    }

    fn hash(&self, text: &str) -> String {
        self.preview(text).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A preview and its apply, a second after the one before.
    fn save(&self, text: &str) -> Result<Value, ErrorBody> {
        self.clock.advance(Duration::from_secs(1));
        self.apply(text, &self.hash(text))
    }

    /// The names of the backup sets, sorted.
    fn sets(&self) -> Vec<String> {
        let dir = self.setup.dir.paths.backups_dir(&self.key);
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// The bytes the set `set` holds of the skill's file.
    fn kept(&self, set: &str) -> Vec<u8> {
        let dir = self.setup.dir.paths.backups_dir(&self.key);
        fs::read(dir.join(set).join(FILE)).unwrap()
    }
}

fn conflict(reason: &str) -> ErrorBody {
    error(ErrorCode::Conflict, Some(reason), None)
}

fn refused(why: &str) -> ErrorBody {
    let detail = json!({"why": why});
    error(ErrorCode::Conflict, Some("file-refused"), Some(detail))
}

fn written() -> Value {
    json!({"written": [FILE], "backup": true, "notes": []})
}

#[test]
fn pos_an_edit_is_previewed_and_applied() {
    let rig = Rig::new();
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(rig.path(), fs::Permissions::from_mode(0o644)).unwrap();
        move |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777
    };

    let preview = rig.preview(NEW).unwrap();

    let line = |kind: &str, text: &str| json!({"kind": kind, "text": text});
    assert_eq!(preview["file"], json!(FILE));
    assert_eq!(preview["changed"], json!(true));
    assert_eq!(preview["more"], json!(0));
    assert_eq!(
        preview["diff"],
        json!([{"old_start": 2, "new_start": 2, "lines": [
            line("same", "description: demo"),
            line("same", "---"),
            line("same", "one"),
            line("removed", "two"),
            line("added", "2"),
            line("same", "three"),
        ]}])
    );
    let hash = preview["hash"].as_str().unwrap();
    assert_eq!(hash.len(), 64);
    assert_eq!(rig.on_disk(), OLD.as_bytes(), "a preview writes nothing");
    assert_eq!(rig.sets(), Vec::<String>::new());

    assert_eq!(rig.apply(NEW, hash), Ok(written()));

    assert_eq!(rig.on_disk(), NEW.as_bytes());
    let sets = rig.sets();
    assert_eq!(sets.len(), 1);
    assert_eq!(rig.kept(&sets[0]), OLD.as_bytes());
    #[cfg(unix)]
    assert_eq!(mode(&rig.path()), 0o644);
}

#[cfg(unix)]
#[test]
fn pos_a_private_skill_stays_private() {
    use std::os::unix::fs::PermissionsExt;

    let rig = Rig::new();
    fs::set_permissions(rig.path(), fs::Permissions::from_mode(0o600)).unwrap();

    assert_eq!(rig.save(NEW), Ok(written()));

    let mode = fs::metadata(rig.path()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn pos_crlf_stays() {
    let rig = Rig::new();
    let crlf = |text: &str| text.replace('\n', "\r\n");
    rig.put(crlf(OLD).as_bytes());

    for text in [NEW.to_owned(), crlf(NEW)] {
        let preview = rig.preview(&text).unwrap();
        let lines = preview["diff"][0]["lines"].as_array().unwrap();
        let changed: Vec<_> = lines.iter().filter(|l| l["kind"] != "same").collect();
        assert_eq!(
            changed,
            [
                &json!({"kind": "removed", "text": "two"}),
                &json!({"kind": "added", "text": "2"}),
            ],
            "{text:?}"
        );
    }

    assert_eq!(rig.save(NEW), Ok(written()));
    assert_eq!(rig.on_disk(), crlf(NEW).as_bytes());

    // The page's text with CRLF line ends changes nothing.
    let answer = rig.save(&crlf(NEW)).unwrap();
    assert_eq!(answer["written"], json!([]));
}

#[test]
fn pos_a_file_with_no_line_end_takes_lf() {
    let rig = Rig::new();
    rig.put(b"x");

    assert_eq!(rig.save(&NEW.replace('\n', "\r\n")), Ok(written()));

    assert_eq!(rig.on_disk(), NEW.as_bytes());
}

#[test]
fn pos_a_change_of_the_last_line_end_is_shown_as_one() {
    let rig = Rig::new();

    let preview = rig.preview(OLD.trim_end()).unwrap();

    let lines = preview["diff"][0]["lines"].as_array().unwrap();
    assert_eq!(
        lines[lines.len() - 2..],
        [
            json!({"kind": "removed", "text": "three"}),
            json!({"kind": "added", "text": "three", "no_newline": true}),
        ]
    );
}

#[test]
fn pos_the_byte_order_mark_of_a_file_stays() {
    let marked = |text: &str| format!("\u{feff}{text}");
    // With and without the mark in the page's text, the file keeps its own.
    for text in [marked(NEW), NEW.to_owned()] {
        let rig = Rig::new();
        rig.put(marked(OLD).as_bytes());

        assert_eq!(rig.save(&text), Ok(written()), "{text:?}");

        assert_eq!(rig.on_disk(), marked(NEW).as_bytes(), "{text:?}");
        assert_eq!(rig.kept(&rig.sets()[0]), marked(OLD).as_bytes());
    }
}

#[test]
fn neg_a_file_without_a_byte_order_mark_gets_none() {
    let rig = Rig::new();

    assert_eq!(rig.save(&format!("\u{feff}{NEW}")), Ok(written()));

    assert_eq!(rig.on_disk(), NEW.as_bytes());
}
