//! Tests of the scan of command and skill folders and of the order of its rows.
//!
//! Over 400 lines: all the cases of one scan, which share their folders.

use std::fs;
use std::path::{Path, PathBuf};

use nika_kernel::ids::PluginName;
use nika_kernel::view::CommandRow;
use nika_platform::paths::real_path;
use nika_platform::project_fs::ProjectRoot;
use nika_platform::testing::TempDir;
use nika_platform::user::{Owner, current_owner};
use serde_json::{Map, Value, json};

use super::*;
use crate::front_matter::Header;
use crate::testing::ClaudeFixture;

/// A Claude folder, a project and the plugins listed as installed.
struct World {
    claude: ClaudeFixture,
    _tmp: TempDir,
    project: PathBuf,
    plugins: Map<String, Value>,
    owner: Owner,
}

impl World {
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let project = real_path(tmp.path()).unwrap();
        Self {
            claude: ClaudeFixture::new(),
            _tmp: tmp,
            project,
            plugins: Map::new(),
            owner: current_owner().unwrap(),
        }
    }

    /// Writes a file below the Claude folder.
    fn user(&self, rel: &str, text: &str) {
        self.claude.raw(rel, text.as_bytes());
    }

    /// Writes a file below the project's `.claude`.
    fn project(&self, rel: &str, text: &str) {
        put(&self.project.join(".claude").join(rel), text);
    }

    /// Lists the plugin `id` as installed, in its own folder of the cache, which it gives.
    fn plugin(&mut self, id: &str) -> PathBuf {
        let dir = self.claude.root().join("plugins/cache").join(id);
        fs::create_dir_all(&dir).unwrap();
        self.plugins.insert(
            id.to_owned(),
            json!([{"installPath": dir, "scope": "user"}]),
        );
        let list = json!({"plugins": self.plugins}).to_string();
        self.user("plugins/installed_plugins.json", &list);
        dir
    }

    fn scan_with(&self, project: bool, after_check: &dyn Fn(&Path)) -> Scan {
        let root = project.then(|| ProjectRoot::open(&self.project, &self.owner).unwrap());
        let dir = self.claude.dir();
        let places = Places {
            claude: &dir,
            project: root.as_ref(),
        };
        scan_with(&places, &self.owner, after_check)
    }

    fn scan(&self) -> Scan {
        self.scan_with(true, &|_| {})
    }

    /// The rows that are no built-ins, with no plugin switched on.
    fn rows(&self) -> Vec<CommandRow> {
        own(order(&self.scan(), &[]))
    }

    fn names(&self) -> Vec<String> {
        names(&self.rows())
    }
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn own(rows: Vec<CommandRow>) -> Vec<CommandRow> {
    rows.into_iter().filter(|r| r.source != "builtin").collect()
}

fn names(rows: &[CommandRow]) -> Vec<String> {
    rows.iter().map(|row| row.name.clone()).collect()
}

fn header(lines: &str) -> String {
    format!("---\n{lines}\n---\nThe body.\n")
}

fn id(text: &str) -> PluginName {
    PluginName::parse(text).unwrap()
}

#[test]
fn pos_rows_of_every_source_with_their_names() {
    let mut w = World::new();
    w.user(
        "commands/a.md",
        &header("description: A\nargument-hint: <x>\nsecret: s"),
    );
    w.user("commands/file.md", &header("name: renamed"));
    w.user("commands/bare.md", "no header");
    w.project("skills/b/SKILL.md", &header("description: B"));
    let plugin = w.plugin("p@m");
    put(&plugin.join("commands/c.md"), &header("description: C"));

    let scan = w.scan();
    let all = order(&scan, &[]);
    let found = own(all.clone());

    let seen: Vec<(&str, &str)> = found
        .iter()
        .map(|r| (r.name.as_str(), r.source.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            ("b", "project"),
            ("a", "user"),
            ("bare", "user"),
            ("renamed", "user"),
            ("p:c", "p"),
        ]
    );
    assert_eq!(found[1].description.as_deref(), Some("A"));
    assert_eq!(found[1].argument_hint.as_deref(), Some("<x>"));
    assert_eq!(
        (found[2].description.as_deref(), found[2].dialog),
        (None, false)
    );

    let builtin = |name: &str| all.iter().find(|r| r.name == name).unwrap();
    assert_eq!(all.len() - found.len(), BUILTINS.len());
    assert_eq!(BUILTINS.len(), 62);
    assert!(!builtin("compact").dialog);
    assert!(builtin("model").dialog);
    assert_eq!(builtin("compact").source, "builtin");
    assert_eq!(
        builtin("compact").argument_hint.as_deref(),
        Some("[instructions]")
    );
    assert_eq!(builtin("diff").argument_hint, None);

    // Only the five keys of a header leave the scan.
    let skill = &scan.skills()[0];
    assert_eq!(
        (skill.folder.as_str(), &skill.source),
        ("b", &Source::Project)
    );
    w.user(
        "skills/u/SKILL.md",
        &header("name: u2\nsecret: s\nmodel: m"),
    );
    let scan = w.scan();
    let user = scan.skills().iter().find(|s| s.folder == "u").unwrap();
    assert_eq!(
        user.header,
        Header::Fields([("name".to_owned(), "u2".to_owned())].into())
    );
}

#[test]
fn pos_the_order_follows_the_switched_on_plugins() {
    let mut w = World::new();
    w.project("commands/pr.md", "");
    w.user("commands/us.md", "");
    for plugin in ["p1@m", "p2@m"] {
        put(&w.plugin(plugin).join("commands/x.md"), "");
    }
    let scan = w.scan();
    let order_of = |applied: &[PluginName]| -> Vec<String> {
        let all = order(&scan, applied);
        let mut groups: Vec<String> = Vec::new();
        for row in all {
            let word = if row.source == "builtin" {
                "builtin".to_owned()
            } else {
                row.name
            };
            if groups.last() != Some(&word) {
                groups.push(word);
            }
        }
        groups
    };

    assert_eq!(
        order_of(&[id("p2@m")]),
        ["pr", "us", "p2:x", "builtin", "p1:x"]
    );
    assert_eq!(order_of(&[]), ["pr", "us", "builtin", "p1:x", "p2:x"]);
    // A plugin is matched by its whole name.
    assert_eq!(order_of(&[id("p2@other")]), order_of(&[]));

    let no_project = w.scan_with(false, &|_| {});
    assert_eq!(names(&own(order(&no_project, &[]))), ["us", "p1:x", "p2:x"]);
}

#[test]
fn pos_two_marketplaces_with_one_plugin_name_the_first_full_name_wins() {
    let mut w = World::new();
    put(
        &w.plugin("p@a").join("commands/x.md"),
        &header("description: first"),
    );
    let second = w.plugin("p@b");
    put(
        &second.join("commands/x.md"),
        &header("description: second"),
    );
    put(&second.join("commands/y.md"), "");

    let rows = w.rows();

    assert_eq!(names(&rows), ["p:x", "p:y"]);
    assert_eq!(rows[0].description.as_deref(), Some("first"));
}

#[test]
fn pos_a_skill_beats_a_command_of_its_name_unless_hidden() {
    let w = World::new();
    for name in ["x", "hidden", "open"] {
        w.user(
            &format!("commands/{name}.md"),
            &header("description: command"),
        );
    }
    w.user("skills/x/SKILL.md", &header("description: skill"));
    w.user("skills/hidden/SKILL.md", &header("user-invocable: FALSE"));
    w.user("skills/open/SKILL.md", "---\ndescription: cut off\n");

    let rows = w.rows();

    assert_eq!(names(&rows), ["x", "hidden", "open"]);
    let words: Vec<_> = rows.iter().map(|r| r.description.as_deref()).collect();
    assert_eq!(words, [Some("skill"), Some("command"), Some("command")]);
}

#[test]
fn neg_names_and_texts() {
    let w = World::new();
    let long = "n".repeat(100);
    let over = "n".repeat(101);
    for (folder, name) in ["a b", "<a", "-a", ".a", over.as_str(), long.as_str()]
        .iter()
        .enumerate()
    {
        w.user(
            &format!("skills/s{folder}/SKILL.md"),
            &header(&format!("name: {name}")),
        );
    }
    let text = format!("x\u{1}y\u{202e}z {}", "d".repeat(300));
    w.user(
        "commands/t.md",
        &header(&format!("description: {text}\nargument-hint: {text}")),
    );

    let rows = w.rows();

    assert_eq!(names(&rows), [long.as_str(), "t"]);
    let cut = format!("x y z {}", "d".repeat(194));
    assert_eq!(rows[1].description.as_deref(), Some(cut.as_str()));
    assert_eq!(rows[1].argument_hint.as_deref(), Some(cut.as_str()));
}

#[test]
fn neg_only_top_level_files_count() {
    let w = World::new();
    w.user("commands/sub/x.md", "");
    w.user("commands/x.txt", "");
    w.user("commands/folder.md/inside", "");
    w.user("commands/.md", "");
    w.user("skills/loose.md", "");
    w.user("skills/deep/er/SKILL.md", "");
    w.project("commands/sub/y.md", "");
    w.project("commands/y.txt", "");
    assert_eq!(w.names(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn neg_a_skill_file_that_is_a_link_or_a_pipe_is_not_read() {
    use std::os::unix::fs::symlink;

    let w = World::new();
    w.user("elsewhere.md", &header("description: linked"));
    let real = w.claude.root().join("elsewhere.md");
    for folder in ["skills/link", "skills/pipe", "commands"] {
        fs::create_dir_all(w.claude.root().join(folder)).unwrap();
    }
    symlink(&real, w.claude.root().join("skills/link/SKILL.md")).unwrap();
    symlink(&real, w.claude.root().join("commands/link.md")).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(w.claude.root().join("skills/pipe/SKILL.md"))
        .status()
        .unwrap();
    assert!(made.success());

    // An open that blocks fails the test instead of hanging it.
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(w.names()));
    assert_eq!(
        answer.recv_timeout(std::time::Duration::from_secs(5)),
        Ok(Vec::new())
    );
}

#[test]
fn neg_the_limits_hold() {
    let mut w = World::new();
    for n in 0..201 {
        w.user(&format!("commands/c{n:03}.md"), "");
    }
    let scan = w.scan();
    let rows = own(order(&scan, &[]));
    assert_eq!(rows.len(), 200);
    assert_eq!(rows[199].name, "c199");
    assert_eq!(scan.opens, 200);

    // 200 of the user and 11 plugins of 200: 2,400 files.
    for plugin in 0..11 {
        let dir = w.plugin(&format!("p{plugin:02}@m")).join("commands");
        fs::create_dir_all(&dir).unwrap();
        for n in 0..200 {
            fs::write(dir.join(format!("c{n:03}.md")), "").unwrap();
        }
    }
    let scan = w.scan();
    assert_eq!(scan.opens, 2000);
    let all = order(&scan, &[id("p08@m")]);
    assert_eq!(all.len(), 1000);
    // The plugins give way, never a built-in or a command of the user's own.
    assert_eq!(
        all.iter().filter(|r| r.source == "builtin").count(),
        BUILTINS.len()
    );
    assert_eq!(all.iter().filter(|r| r.source == "user").count(), 200);
}

#[test]
fn neg_a_listing_reads_no_more_names_than_its_bound() {
    let w = World::new();
    for n in 0..10 {
        w.user(&format!("commands/c{n}.md"), "");
    }
    let dir = w.claude.root().join("commands");
    assert_eq!(listed(&dir, 3, &|_| true).len(), 3);
    assert_eq!(listed(&dir, 100, &|_| true).len(), 10);
}

#[cfg(unix)]
#[test]
fn neg_a_plugin_folder_that_leads_out_of_the_cache_is_not_read() {
    use std::os::unix::fs::symlink;

    let mut w = World::new();
    let outside = TempDir::new().unwrap();
    put(&outside.path().join("skills/s/SKILL.md"), "");
    put(&outside.path().join("commands/c.md"), "");
    put(&outside.path().join("SKILL.md"), "");
    let plugin = w.plugin("p@m");
    for folder in ["skills", "commands"] {
        symlink(outside.path().join(folder), plugin.join(folder)).unwrap();
    }
    let other = w.plugin("q@m");
    fs::create_dir_all(other.join("skills")).unwrap();
    symlink(outside.path(), other.join("skills/out")).unwrap();
    // A link that stays in the cache is followed.
    put(&plugin.join("real/in/SKILL.md"), "");
    symlink(plugin.join("real/in"), other.join("skills/in")).unwrap();

    assert_eq!(w.names(), ["q:in"]);
}

#[cfg(unix)]
#[test]
fn pos_linked_user_folders_are_read_and_links_in_a_project_are_not() {
    use std::os::unix::fs::symlink;

    let w = World::new();
    let store = TempDir::new().unwrap();
    let at = store.path();
    put(&at.join("commands/a.md"), "");
    put(&at.join("skills/b/SKILL.md"), "");
    put(&at.join("one/SKILL.md"), "");
    let claude = w.claude.root();
    symlink(at.join("commands"), claude.join("commands")).unwrap();
    symlink(at.join("skills"), claude.join("skills")).unwrap();
    symlink(at.join("one"), at.join("skills/c")).unwrap();
    assert_eq!(w.names(), ["b", "c", "a"]);

    // The whole of Claude's folder behind a link.
    let link = at.join("claude");
    symlink(claude, &link).unwrap();
    let dir = ClaudeDir::at(link);
    let places = Places {
        claude: &dir,
        project: None,
    };
    assert_eq!(
        names(&own(order(&scan(&places, &w.owner), &[]))),
        ["b", "c", "a"]
    );

    let user = World::new();
    let project = &user.project;
    // A folder of the project itself, linked from where a skill folder would be.
    put(&project.join("kept/SKILL.md"), "");
    for part in [
        ".claude",
        ".claude/commands",
        ".claude/skills",
        ".claude/skills/out",
    ] {
        fs::remove_dir_all(project.join(".claude")).ok();
        fs::remove_file(project.join(".claude")).ok();
        let link = project.join(part);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        let target = match part {
            ".claude" => at.to_path_buf(),
            ".claude/commands" => at.join("commands"),
            ".claude/skills" => at.join("skills"),
            _ => at.join("one"),
        };
        symlink(target, &link).unwrap();
        assert_eq!(user.names(), Vec::<String>::new(), "{part}");
    }
    symlink(project.join("kept"), project.join(".claude/skills/in")).unwrap();
    assert_eq!(user.names(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn neg_a_folder_swapped_during_the_scan_gives_nothing_from_outside() {
    use std::os::unix::fs::symlink;

    let outside = TempDir::new().unwrap();
    put(
        &outside.path().join("commands/c.md"),
        &header("name: outside"),
    );
    put(
        &outside.path().join("skills/s/SKILL.md"),
        &header("name: outside-skill"),
    );
    put(
        &outside.path().join("s/SKILL.md"),
        &header("name: outside-skill"),
    );
    // Puts `folder` aside for a link out, once, when a file below it is about to be read.
    let swap = |folder: PathBuf, target: PathBuf| {
        move |file: &Path| {
            let text = file.to_string_lossy();
            let hit = text.contains("commands/c.md") || text.contains("SKILL.md");
            if hit && !folder.with_extension("away").exists() {
                fs::rename(&folder, folder.with_extension("away")).unwrap();
                symlink(&target, &folder).unwrap();
            }
        }
    };

    for (kind, rel) in [
        ("commands", "commands/c.md"),
        ("skills", "skills/s/SKILL.md"),
    ] {
        // A plugin's folder.
        let mut w = World::new();
        let plugin = w.plugin("p@m");
        put(&plugin.join(rel), "");
        let hook = swap(plugin.join(kind), outside.path().join(kind));
        assert_eq!(
            names(&own(order(&w.scan_with(false, &hook), &[]))),
            Vec::<String>::new(),
            "{kind}"
        );

        // The project's.
        let w = World::new();
        w.project(rel, "");
        let folder = w.project.join(".claude").join(kind);
        let hook = swap(folder, outside.path().join(kind));
        assert_eq!(
            names(&own(order(&w.scan_with(true, &hook), &[]))),
            Vec::<String>::new(),
            "{kind}"
        );
    }
}

#[test]
fn neg_missing_or_broken_files_leave_the_built_ins() {
    let w = World::new();
    let only = |w: &World| {
        let all = order(&w.scan(), &[id("p@m")]);
        assert_eq!(all.len(), BUILTINS.len());
        assert!(all.iter().all(|r| r.source == "builtin"));
    };
    only(&w);
    w.user("commands", "a file where a folder belongs");
    w.user("skills/empty/other", "");
    w.project("commands", "a file");
    for list in ["", "[]", "{\"plugins\": []}", "{\"plugins\": {\"p@m\": 1}}"] {
        w.user("plugins/installed_plugins.json", list);
        only(&w);
    }
}
