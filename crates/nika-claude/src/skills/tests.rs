//! Tests of the skill rows over synthetic folders, and of what makes a text editable.

use std::fs;
use std::path::{Path, PathBuf};

use nika_kernel::text::clean_block;
use nika_kernel::view::{SkillReason, SkillRow, SkillSource};
use nika_platform::paths::real_path;
use nika_platform::project_fs::ProjectRoot;
use nika_platform::testing::TempDir;
use nika_platform::user::{Owner, current_owner};
use serde_json::{Map, Value, json};

use super::*;
use crate::commands::{Places, order, scan};
use crate::testing::ClaudeFixture;

/// A Claude folder, a project and the plugins listed as installed.
struct World {
    claude: ClaudeFixture,
    _tmp: TempDir,
    project: PathBuf,
    plugins: Map<String, Value>,
    owner: Owner,
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A header of the given lines.
fn header(lines: &str) -> String {
    format!("---\n{lines}\n---\nbody\n")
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

    fn user(&self, folder: &str, lines: &str) {
        let path = self.claude.root().join("skills").join(folder);
        put(&path.join("SKILL.md"), &header(lines));
    }

    fn project(&self, folder: &str, lines: &str) {
        let path = self.project.join(".claude/skills").join(folder);
        put(&path.join("SKILL.md"), &header(lines));
    }

    /// Writes a skill of the plugin `id`, listed as installed.
    fn plugin(&mut self, id: &str, folder: &str, lines: &str) {
        let dir = self.claude.root().join("plugins/cache").join(id);
        put(
            &dir.join("skills").join(folder).join("SKILL.md"),
            &header(lines),
        );
        self.plugins.insert(
            id.to_owned(),
            json!([{"installPath": dir, "scope": "user"}]),
        );
        let list = json!({"plugins": self.plugins}).to_string();
        self.claude
            .raw("plugins/installed_plugins.json", list.as_bytes());
    }

    fn scanned(&self) -> Scan {
        let root = ProjectRoot::open(&self.project, &self.owner).unwrap();
        let dir = self.claude.dir();
        let places = Places {
            claude: &dir,
            project: Some(&root),
        };
        scan(&places, &self.owner)
    }

    fn skills(&self) -> Vec<Skill> {
        rows(&self.scanned())
    }
}

fn names(skills: &[Skill]) -> Vec<&str> {
    skills.iter().map(|s| s.row.name.as_str()).collect()
}

fn row<'a>(skills: &'a [Skill], name: &str) -> &'a SkillRow {
    &skills.iter().find(|s| s.row.name == name).unwrap().row
}

#[test]
fn pos_rows_by_folder() {
    let mut world = World::new();
    world.user("a", "description: mine");
    world.project("a", "description: theirs");
    world.project("B", "description: second");
    world.plugin("p@m", "c", "description: brought");

    let skills = world.skills();

    assert_eq!(names(&skills), ["a", "B", "c"]);
    let a = SkillRow {
        name: "a".to_owned(),
        menu_name: None,
        settable: true,
        sources: vec![SkillSource::User, SkillSource::Project],
        plugin: None,
        description: Some("theirs".to_owned()),
        user_invocable: true,
        model_invocable: true,
    };
    assert_eq!(skills[0].row, a);
    assert_eq!(skills[0].folder.as_deref(), Some("a"));
    let sources: Vec<_> = skills[0].headers.iter().map(|h| h.source).collect();
    assert_eq!(sources, a.sources);
    assert_eq!(skills[0].headers[0].fields["description"], "mine");
    assert_eq!(skills[1].row.sources, [SkillSource::Project]);
    let c = &skills[2];
    assert_eq!(c.row.sources, [SkillSource::Plugin]);
    assert_eq!(c.row.plugin.as_ref().map(PluginName::as_str), Some("p@m"));
    assert_eq!((c.row.settable, c.folder.as_deref()), (false, None));
    assert_eq!(c.headers[0].source, SkillSource::Plugin);
}

#[test]
fn pos_a_header_name_that_differs_is_the_menu_name() {
    let world = World::new();
    world.user("odd", "name: odd-name");
    world.user("same", "name: same");
    world.user("out", "name: other\nuser-invocable: False");
    world.user("spaced", "name: a b");

    let skills = world.skills();

    assert_eq!(row(&skills, "odd").menu_name.as_deref(), Some("odd-name"));
    for name in ["same", "out", "spaced"] {
        assert_eq!(row(&skills, name).menu_name, None, "{name}");
    }
    let commands = order(&world.scanned(), &[]);
    assert!(commands.iter().any(|c| c.name == "odd-name"));
}

#[test]
fn pos_flags() {
    let world = World::new();
    world.user("hidden", "user-invocable: false");
    world.user("manual", "disable-model-invocation: TRUE");
    world.user("yes", "user-invocable: yes\ndisable-model-invocation: yes");
    // The project's header gives the flags of a folder of both.
    world.user("both", "user-invocable: false");
    world.project("both", "disable-model-invocation: true");

    let skills = world.skills();

    let flags = |name| {
        let row = row(&skills, name);
        (row.user_invocable, row.model_invocable)
    };
    assert_eq!(flags("hidden"), (false, true));
    assert_eq!(flags("manual"), (true, false));
    assert_eq!(flags("yes"), (true, true));
    assert_eq!(flags("both"), (true, false));
}

#[test]
fn pos_texts_are_cleaned_and_cut_at_300() {
    let world = World::new();
    let long = "é".repeat(301);
    world.user(
        "a",
        &format!("description: {long}\nargument-hint: \u{1b}[2m<x>\u{202e}\nname:"),
    );

    let skills = world.skills();

    let cut = "é".repeat(300);
    assert_eq!(skills[0].row.description.as_deref(), Some(cut.as_str()));
    let fields = &skills[0].headers[0].fields;
    assert_eq!(fields["description"], cut);
    assert_eq!(fields["argument-hint"], "<x>");
    // Nothing is left of an empty value.
    assert_eq!(fields.len(), 2);
}

#[test]
fn neg_folders_with_other_names_cannot_be_set() {
    let world = World::new();
    world.user("a b", "description: spaced");
    world.user("a\u{202e}", "description: turned");
    world.user("\u{200b}", "description: nothing");
    world.project("c d", "description: theirs");
    world.user("z", "description: plain");

    let skills = world.skills();

    assert_eq!(names(&skills), ["z", "a", "a b", "c d"]);
    let settable: Vec<_> = skills.iter().map(|s| s.row.settable).collect();
    assert_eq!(settable, [true, false, false, false]);
    assert!(skills[1..].iter().all(|s| s.folder.is_none()));
    // `Debug` would write it as `\u{202e}`: the raw name is nowhere in the row.
    assert!(!format!("{:?}", skills[1]).contains("202e"));
}

#[cfg(unix)]
#[test]
fn neg_a_linked_project_skill_is_not_listed() {
    use std::os::unix::fs::symlink;

    let world = World::new();
    let outside = TempDir::new().unwrap();
    put(&outside.path().join("SKILL.md"), &header("name: out"));
    world.project("real", "description: real");
    let skills = world.project.join(".claude/skills");
    symlink(outside.path(), skills.join("out")).unwrap();
    symlink(skills.join("real"), skills.join("in")).unwrap();
    fs::create_dir(skills.join("file")).unwrap();
    symlink(skills.join("real/SKILL.md"), skills.join("file/SKILL.md")).unwrap();

    assert_eq!(names(&world.skills()), ["real"]);
}

#[test]
fn pos_a_plugin_has_one_row_for_a_name() {
    let mut world = World::new();
    world.plugin("p@m", "one", "name: same\ndescription: first");
    world.plugin("p@m", "two", "name: same\ndescription: second");
    world.plugin("p@m", "three", "description: by folder");
    world.plugin("p@m", "bad", "name: a b");
    world.plugin("q@m", "one", "name: same");

    let skills = world.skills();

    let rows: Vec<_> = skills
        .iter()
        .map(|s| {
            let plugin = s.row.plugin.as_ref().unwrap().as_str();
            (plugin, s.row.name.as_str())
        })
        .collect();
    assert_eq!(rows, [("p@m", "same"), ("p@m", "three"), ("q@m", "same")]);
    assert_eq!(skills[0].row.description.as_deref(), Some("first"));
}

#[test]
fn neg_500_rows_at_most_user_and_project_first() {
    let mut world = World::new();
    for n in 0..200 {
        world.user(&format!("u{n:03}"), "");
        world.project(&format!("r{n:03}"), "");
        world.plugin("p@m", &format!("p{n:03}"), "");
    }
    for n in 0..200 {
        world.plugin("q@m", &format!("q{n:03}"), "");
    }

    let skills = world.skills();

    assert_eq!(skills.len(), 500);
    let brought = skills.iter().filter(|s| s.row.plugin.is_some()).count();
    assert_eq!(brought, 100);
    assert!(skills[..400].iter().all(|s| s.row.plugin.is_none()));
}

#[test]
fn pos_a_text_with_one_kind_of_line_end_can_be_kept() {
    for text in ["", "a\tb\nc\n", "a\r\nb\r\n", "é\u{feff}\u{1f600}\n"] {
        assert_eq!(edit_reason(text), None, "{text:?}");
    }
}

#[test]
fn neg_mixed_line_ends_are_named_before_a_control_character() {
    for text in ["a\r\nb\n", "a\rb", "a\rb\n", "a\r\r\n", "a\u{200b}\r\nb\n"] {
        assert_eq!(
            edit_reason(text),
            Some(SkillReason::MixedLineEnds),
            "{text:?}"
        );
    }
    for text in ["a\u{200b}", "a\u{1b}[2m\r\n", "\u{0}", "\u{9f}\n"] {
        assert_eq!(
            edit_reason(text),
            Some(SkillReason::ControlCharacter),
            "{text:?}"
        );
    }
}

#[test]
fn neg_every_character_shown_text_would_lose_stops_an_edit() {
    // The line ends are judged apart.
    for c in (0..=0xffff_u32).filter_map(char::from_u32) {
        if matches!(c, '\r' | '\n') {
            continue;
        }
        let text = format!("a{c}b");
        let changed = clean_block(&text, 3) != Some(text.clone());
        let refused = edit_reason(&text) == Some(SkillReason::ControlCharacter);
        assert_eq!(refused, changed, "U+{:04X}", u32::from(c));
    }
}
