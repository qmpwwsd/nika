//! Tests of what is read of one plugin: its manifest, its options and its components.
//!
//! Over 400 lines: all the cases of one reader, which share their plugin folder.

use std::fs;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

use nika_kernel::ids::PluginName;
use nika_kernel::view::{Components, OptionKind, PAGE_MAX, PluginInfo, PluginOption};
use nika_platform::testing::TempDir;
use nika_platform::user::{Owner, current_owner};
use serde_json::{Map, Value, json};

use super::*;
use crate::testing::ClaudeFixture;

const ID: &str = "p@m";

/// A Claude folder with `p@m` installed for the user in its own folder of the cache.
struct World {
    claude: ClaudeFixture,
    owner: Owner,
    plugin: PathBuf,
}

impl World {
    fn new() -> Self {
        let claude = ClaudeFixture::new();
        let plugin = claude.root().join("plugins/cache/m/p/1");
        fs::create_dir_all(&plugin).unwrap();
        let world = Self {
            claude,
            owner: current_owner().unwrap(),
            plugin,
        };
        world.records(&json!([{"scope": "user", "installPath": world.plugin, "version": "1"}]));
        world
    }

    fn records(&self, records: &Value) {
        let text = json!({"plugins": {ID: records}}).to_string();
        self.claude
            .raw("plugins/installed_plugins.json", text.as_bytes());
    }

    fn put(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = self.plugin.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn manifest(&self, text: &[u8]) {
        self.put(".claude-plugin/plugin.json", text);
    }

    fn info(&self) -> Result<PluginInfo, InfoError> {
        info(&self.claude.dir(), &self.owner, &id(ID), None)
    }

    fn of(&self, manifest: &Value) -> PluginInfo {
        self.manifest(manifest.to_string().as_bytes());
        self.info().unwrap()
    }

    /// [`Self::info`] with a hook that runs before each file or folder is read.
    #[cfg(unix)]
    fn info_with(&self, before: &dyn Fn(&Path)) -> Result<PluginInfo, InfoError> {
        info_with(&self.claude.dir(), &self.owner, &id(ID), None, before)
    }
}

fn id(text: &str) -> PluginName {
    PluginName::parse(text).unwrap()
}

fn refused(why: ManifestRefusal) -> Result<PluginInfo, InfoError> {
    Err(InfoError::Refused(why))
}

fn components(world: &World) -> Components {
    world.info().unwrap().components
}

#[test]
fn pos_a_full_manifest() {
    let w = World::new();
    for skill in ["one", "two", "three"] {
        w.put(&format!("skills/{skill}/SKILL.md"), b"x");
        w.put(&format!("commands/{skill}.md"), b"x");
        w.put(&format!("agents/{skill}.md"), b"x");
    }
    // Neither counts.
    fs::create_dir_all(w.plugin.join("skills/empty")).unwrap();
    fs::create_dir_all(w.plugin.join("commands/folder.md")).unwrap();
    w.put("skills/loose.md", b"x");
    w.put("agents/notes.txt", b"x");
    w.put("hooks/hooks.json", b"{}");
    w.put(".mcp.json", b"{}");

    let info = w.of(&json!({
        "name": "Demo Tools",
        "version": "2.1.0",
        "description": "Tools for demos",
        "author": {"name": "Demo Author", "email": "AUTHOR-MARKER"},
        "homepage": "HOMEPAGE-MARKER",
        "userConfig": {
            "api_url": {"type": "string", "title": "API URL", "description": "Where to send it",
                "required": true, "default": "demo"},
            "depth": {"type": "number", "default": 3, "required": "yes"},
            "fast": {"type": "boolean", "default": false},
            "in_file": {"type": "file", "options": ["a", 5, "b"]},
            "out_dir": {"type": "directory", "default": ["x"]},
        },
    }));

    let expected = PluginInfo {
        id: id(ID),
        installed: info.installed.clone(),
        manifest: true,
        name: "Demo Tools".to_owned(),
        version: Some("2.1.0".to_owned()),
        description: Some("Tools for demos".to_owned()),
        author: Some("Demo Author".to_owned()),
        components: Components {
            skills: 3,
            commands: 3,
            agents: 3,
            hooks: true,
            mcp: true,
            lsp: false,
        },
        options: full_options(),
        options_sensitive: 0,
        options_more: 0,
    };
    assert_eq!(info, expected);
    assert!(info.installed.user);
    assert_eq!(info.installed.version.as_deref(), Some("1"));
    assert!(!serde_json::to_string(&info).unwrap().contains("MARKER"));
}

/// The options [`pos_a_full_manifest`] expects.
fn full_options() -> Vec<PluginOption> {
    let option = |key: &str, kind| PluginOption {
        key: key.to_owned(),
        kind,
        title: None,
        description: None,
        required: false,
        default: None,
        choices: Vec::new(),
    };
    vec![
        PluginOption {
            title: Some("API URL".to_owned()),
            description: Some("Where to send it".to_owned()),
            required: true,
            default: Some("demo".to_owned()),
            ..option("api_url", OptionKind::String)
        },
        PluginOption {
            default: Some("3".to_owned()),
            ..option("depth", OptionKind::Number)
        },
        PluginOption {
            default: Some("false".to_owned()),
            ..option("fast", OptionKind::Boolean)
        },
        PluginOption {
            choices: vec!["a".to_owned(), "b".to_owned()],
            ..option("in_file", OptionKind::File)
        },
        option("out_dir", OptionKind::Directory),
    ]
}

#[test]
fn pos_an_author_may_be_a_string_and_a_byte_order_mark_is_skipped() {
    let w = World::new();
    w.manifest("\u{feff}{\"author\": \"A. Writer\"}".as_bytes());
    let info = w.info().unwrap();
    assert_eq!(info.author.as_deref(), Some("A. Writer"));
    assert_eq!(info.name, "p");
}

#[test]
fn pos_components_are_counted_without_opening_them() {
    let w = World::new();
    for n in 0..201 {
        w.put(&format!("agents/a{n:03}.md"), b"x");
    }
    fs::create_dir_all(w.plugin.join("commands")).unwrap();
    w.put("hooks/hooks.json", b"{}");
    w.put(".lsp.json", b"{}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let made = std::process::Command::new("mkfifo")
            .arg(w.plugin.join("commands/x.md"))
            .status()
            .unwrap();
        assert!(made.success());
        let hooks = w.plugin.join("hooks/hooks.json");
        fs::set_permissions(hooks, fs::Permissions::from_mode(0o000)).unwrap();
    }
    #[cfg(not(unix))]
    w.put("commands/x.md", b"x");

    // An open that blocks fails the test instead of hanging it.
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(components(&w)));
    let found = answer.recv_timeout(std::time::Duration::from_secs(5));

    let expected = Components {
        skills: 0,
        commands: 1,
        agents: 200,
        hooks: true,
        mcp: false,
        lsp: true,
    };
    assert_eq!(found, Ok(expected));
}

#[cfg(unix)]
#[test]
fn neg_links_in_a_plugin_folder_are_not_counted() {
    use std::os::unix::fs::symlink;

    let outside = TempDir::new().unwrap();
    for rel in ["skills/s/SKILL.md", "commands/c.md", "hooks.json"] {
        let path = outside.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }
    let w = World::new();
    let link = |from: &str, to: &str| {
        symlink(outside.path().join(from), w.plugin.join(to)).unwrap();
    };
    fs::create_dir_all(w.plugin.join("agents")).unwrap();
    fs::create_dir_all(w.plugin.join("skills")).unwrap();
    link("commands", "commands");
    link("commands/c.md", "agents/c.md");
    link("skills/s", "skills/s");
    link("", "hooks");
    link("hooks.json", ".mcp.json");

    let none = Components {
        skills: 0,
        commands: 0,
        agents: 0,
        hooks: false,
        mcp: false,
        lsp: false,
    };
    assert_eq!(components(&w), none);
}

#[test]
fn pos_no_manifest_folder_is_no_error() {
    let w = World::new();
    w.put("commands/c.md", b"x");
    let check = |w: &World| {
        let info = w.info().unwrap();
        assert!(!info.manifest);
        assert_eq!(info.name, "p");
        assert_eq!(
            (info.version, info.description, info.author),
            (None, None, None)
        );
        assert_eq!(info.options, []);
        assert_eq!(info.components.commands, 1);
    };
    check(&w);
    // The folder without the file is the same.
    fs::create_dir_all(w.plugin.join(".claude-plugin")).unwrap();
    check(&w);
}

#[test]
fn neg_a_manifest_behind_a_link_a_file_a_fifo_or_two_links_is_refused_by_word() {
    let file_as_folder = World::new();
    file_as_folder.put(".claude-plugin", b"{}");
    assert_eq!(file_as_folder.info(), refused(ManifestRefusal::NotAFolder));

    let folder_as_file = World::new();
    fs::create_dir_all(folder_as_file.plugin.join(".claude-plugin/plugin.json")).unwrap();
    assert_eq!(folder_as_file.info(), refused(ManifestRefusal::NotRegular));

    let two_links = World::new();
    let manifest = two_links.put(".claude-plugin/plugin.json", b"{}");
    fs::hard_link(manifest, two_links.plugin.join("second.json")).unwrap();
    assert_eq!(two_links.info(), refused(ManifestRefusal::NotRegular));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let outside = TempDir::new().unwrap();
        fs::write(outside.path().join("plugin.json"), "{}").unwrap();

        let folder = World::new();
        symlink(outside.path(), folder.plugin.join(".claude-plugin")).unwrap();
        assert_eq!(folder.info(), refused(ManifestRefusal::Link));

        let file = World::new();
        fs::create_dir_all(file.plugin.join(".claude-plugin")).unwrap();
        symlink(
            outside.path().join("plugin.json"),
            file.plugin.join(".claude-plugin/plugin.json"),
        )
        .unwrap();
        let error = file.info().unwrap_err();
        assert_eq!(error, InfoError::Refused(ManifestRefusal::Link));
        let shown = format!("{error:?} {error}");
        assert!(!shown.contains("plugins"), "{shown}");

        let pipe = World::new();
        fs::create_dir_all(pipe.plugin.join(".claude-plugin")).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(pipe.plugin.join(".claude-plugin/plugin.json"))
            .status()
            .unwrap();
        assert!(made.success());
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(pipe.info().err()));
        assert_eq!(
            answer.recv_timeout(std::time::Duration::from_secs(5)),
            Ok(Some(InfoError::Refused(ManifestRefusal::NotRegular)))
        );
    }
}

#[test]
fn neg_each_refusal_of_a_read_has_its_word() {
    for (error, why) in [
        (FsError::Link, ManifestRefusal::Link),
        (FsError::NotADir, ManifestRefusal::NotAFolder),
        (FsError::NotRegular, ManifestRefusal::NotRegular),
        (FsError::ForeignOwner, ManifestRefusal::ForeignOwner),
        (FsError::TooLarge, ManifestRefusal::TooLarge),
        (FsError::BadName, ManifestRefusal::Unreadable),
        (
            FsError::Io(std::io::ErrorKind::PermissionDenied),
            ManifestRefusal::Unreadable,
        ),
    ] {
        assert_eq!(refusal_of(error), why, "{error:?}");
    }
}

#[test]
fn neg_a_manifest_over_64_kib_or_not_an_object_is_refused() {
    let w = World::new();
    let sized = |bytes: usize| format!("{{\"name\":\"edge\"}}{}", " ".repeat(bytes - 15));
    assert_eq!(sized(65_536).len(), 65_536);
    w.manifest(sized(65_536).as_bytes());
    assert_eq!(w.info().unwrap().name, "edge");
    w.manifest(sized(65_537).as_bytes());
    assert_eq!(w.info(), refused(ManifestRefusal::TooLarge));

    let bad: [&[u8]; 6] = [b"[]", b"null", b"5", b"", b"{nope", b"{\"n\":\"\xff\xfe\"}"];
    for bad in bad {
        w.manifest(bad);
        assert_eq!(w.info(), refused(ManifestRefusal::NotAManifest), "{bad:?}");
    }
}

#[cfg(unix)]
#[test]
fn neg_a_manifest_folder_swapped_during_the_read_is_refused() {
    use std::os::unix::fs::symlink;

    let outside = TempDir::new().unwrap();
    for rel in [
        "plugin.json",
        ".claude-plugin/plugin.json",
        "skills/a/SKILL.md",
        "a/SKILL.md",
    ] {
        let path = outside.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, r#"{"name": "OUTSIDE"}"#).unwrap();
    }
    // Puts `folder` aside for a link out, once, when `read` is about to be read.
    let swap = |folder: PathBuf, target: PathBuf, read: &'static str| {
        move |path: &Path| {
            if path.ends_with(read) && !folder.with_extension("away").exists() {
                fs::rename(&folder, folder.with_extension("away")).unwrap();
                symlink(&target, &folder).unwrap();
            }
        }
    };

    // The manifest's folder.
    let w = World::new();
    w.manifest(b"{}");
    let folder = w.plugin.join(".claude-plugin");
    let hook = swap(folder, outside.path().to_path_buf(), "plugin.json");
    assert_eq!(w.info_with(&hook), refused(ManifestRefusal::Link));

    // The plugin's folder.
    let w = World::new();
    w.manifest(b"{}");
    let hook = swap(
        w.plugin.clone(),
        outside.path().to_path_buf(),
        "plugin.json",
    );
    assert_eq!(w.info_with(&hook), refused(ManifestRefusal::Link));

    // A component folder, while it is listed.
    let w = World::new();
    fs::create_dir_all(w.plugin.join("skills")).unwrap();
    let hook = swap(
        w.plugin.join("skills"),
        outside.path().join("skills"),
        "skills",
    );
    assert_eq!(w.info_with(&hook).unwrap().components.skills, 0);

    // The plugin's folder, after the manifest was read.
    let w = World::new();
    fs::create_dir_all(w.plugin.join("skills")).unwrap();
    let hook = swap(w.plugin.clone(), outside.path().to_path_buf(), "skills");
    assert_eq!(w.info_with(&hook), refused(ManifestRefusal::Link));

    // The plugin's folder, for one whose manifest is no object.
    let list = TempDir::new().unwrap();
    fs::create_dir_all(list.path().join(".claude-plugin")).unwrap();
    fs::write(list.path().join(".claude-plugin/plugin.json"), "[]").unwrap();
    let w = World::new();
    w.manifest(b"{}");
    let hook = swap(w.plugin.clone(), list.path().to_path_buf(), "plugin.json");
    assert_eq!(w.info_with(&hook), refused(ManifestRefusal::Link));
}

#[test]
fn neg_sensitive_options_are_only_counted() {
    let mut config = Map::new();
    config.insert(
        "kept".to_owned(),
        json!({"type": "string", "sensitive": false}),
    );
    let values = [
        json!(true),
        json!("yes"),
        json!(1),
        json!(null),
        json!("false"),
        json!(0),
        json!({}),
        json!([]),
    ];
    for (n, sensitive) in values.iter().enumerate() {
        config.insert(
            format!("SECRETKEY{n}"),
            json!({"type": "string", "sensitive": sensitive, "title": "SECRET-T",
                "description": "SECRET-D", "default": "SECRET-V", "options": ["SECRET-C"]}),
        );
    }
    // Secret, and of a kind nika does not know: still counted.
    config.insert(
        "SECRETKEY_x".to_owned(),
        json!({"type": "SECRET-K", "sensitive": true}),
    );

    let info = World::new().of(&json!({"userConfig": config}));

    assert_eq!(info.options_sensitive, 9);
    assert_eq!(info.options.len(), 1);
    assert_eq!(info.options[0].key, "kept");
    let shown = format!("{info:?}{}", serde_json::to_string(&info).unwrap());
    assert!(!shown.contains("SECRET"), "{shown}");
}

#[test]
fn neg_the_options_are_bounded_and_their_keys_checked() {
    let long = "x".repeat(400);
    let choices: Vec<String> = (0..21).map(|n| format!("c{n}")).collect();
    let mut config = Map::new();
    for n in 0..55 {
        config.insert(format!("k{n:02}"), json!({"type": "boolean"}));
    }
    config.insert(
        "k00".to_owned(),
        json!({"type": "string", "title": long, "description": long, "default": long,
            "options": choices}),
    );
    config.insert(
        "k01".to_owned(),
        json!({"type": "string", "options": [long]}),
    );
    // Not looked at: beyond the first 50.
    config.insert(
        "k52".to_owned(),
        json!({"type": "string", "sensitive": true}),
    );
    let w = World::new();

    let info = w.of(
        &json!({"name": long, "version": long, "description": long, "author": long,
        "userConfig": config}),
    );

    let length = |text: &Option<String>| text.as_ref().map(|t| t.chars().count());
    assert_eq!(info.name.len(), 100);
    assert_eq!(length(&info.version), Some(40));
    assert_eq!(length(&info.description), Some(300));
    assert_eq!(length(&info.author), Some(100));
    assert_eq!(info.options.len(), 50);
    assert_eq!(info.options[49].key, "k49");
    assert_eq!((info.options_sensitive, info.options_more), (0, 5));
    let first = &info.options[0];
    assert_eq!(length(&first.title), Some(100));
    assert_eq!(length(&first.description), Some(300));
    assert_eq!(length(&first.default), Some(200));
    assert_eq!(first.choices.len(), 20);
    assert_eq!(info.options[1].choices[0].len(), 200);

    let longest = "k".repeat(64);
    let too_long = "k".repeat(65);
    let kind = json!({"type": "string"});
    let info = w.of(&json!({"userConfig": {
        longest.clone(): kind, too_long: kind, "9lead": kind, "has-dash": kind, "": kind,
        "_ok": kind, "not_object": "string", "no_type": {}, "other": {"type": "secret"},
    }}));
    let keys: Vec<&str> = info.options.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(keys, ["_ok", longest.as_str()]);
    for bad in [
        json!([{"type": "string"}]),
        json!("x"),
        json!(null),
        json!(5),
    ] {
        assert_eq!(w.of(&json!({"userConfig": bad})).options, [], "{bad}");
    }
}

#[test]
fn neg_hooks_and_servers_in_a_manifest_are_never_copied() {
    let info = World::new().of(&json!({
        "hooks": {"PreToolUse": [{"command": "MARKER-H"}]},
        "mcpServers": {"s": {"env": {"T": "MARKER-M"}}},
        "lspServers": "MARKER-L",
    }));

    let found = info.components;
    assert_eq!((found.hooks, found.mcp, found.lsp), (true, true, true));
    let shown = format!("{info:?}{}", serde_json::to_string(&info).unwrap());
    assert!(!shown.contains("MARKER"), "{shown}");
}

#[test]
fn neg_a_plugin_that_is_not_installed_or_has_no_folder_in_the_cache() {
    let w = World::new();
    let other = info(&w.claude.dir(), &w.owner, &id("other@m"), None);
    assert_eq!(other, Err(InfoError::NotInstalled));

    let outside = TempDir::new().unwrap();
    w.records(&json!([{"scope": "user", "installPath": outside.path()}]));
    assert_eq!(w.info(), Err(InfoError::NoCache));
}

#[test]
fn pos_the_largest_manifest_of_wide_characters_fits_a_frame() {
    let wide = "\u{1f600}".repeat(300);
    let config: Map<String, Value> = (0..50)
        .map(|n| {
            let option = json!({"type": "string", "description": wide});
            (format!("k{n:02}"), option)
        })
        .collect();
    let manifest = json!({"userConfig": config}).to_string();
    assert!(
        (60_000..=65_536).contains(&manifest.len()),
        "{}",
        manifest.len()
    );
    let w = World::new();
    w.manifest(manifest.as_bytes());

    let info = w.info().unwrap();

    assert_eq!(info.options.len(), 50);
    let size = serde_json::to_vec(&info).unwrap().len();
    assert!(size <= PAGE_MAX, "{size}");
}
