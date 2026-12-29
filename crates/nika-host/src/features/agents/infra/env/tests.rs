//! Tests of the env and path adapters. The two env lists are built from a host env given by the
//! test (never this process's own), for either platform, so every OS tests both. The trust of the
//! chain above `nika` has its own tests in `nika-platform`; here the link logic runs with a check
//! the test gives, and a refusal by the real check is shown once.

use std::ffi::{OsStr, OsString};
#[cfg(unix)]
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use nika_platform::private_fs::FsError;
use nika_platform::trust::Untrusted;

#[cfg(unix)]
use super::refusal_of;
use super::{BaseListEnv, PathedEnv, Platform, agent_env, agent_env_on, exe_folder_paths};
use crate::features::agents::domain::{AgentEnv, AgentEnvBuilder, BinRefused, EnvRefused};

const ACCOUNT: &str = "agent-user";

/// A home folder that is absolute on this OS: only such a `HOME` is kept.
const AGENT_HOME: &str = if cfg!(windows) {
    r"C:\srv\agent-home"
} else {
    "/srv/agent-home"
};

#[cfg(unix)]
#[test]
fn neg_loose_or_escaped_bin_folder_is_untrusted() {
    let folder = Path::new("/w");
    let untrusted = BinRefused::Untrusted(PathBuf::from("/w"));
    assert_eq!(refusal_of(FsError::LooseMode, folder), untrusted);
    assert_eq!(refusal_of(FsError::Escaped, folder), untrusted);
    assert_eq!(
        refusal_of(FsError::BadName, folder),
        BinRefused::Io(io::ErrorKind::InvalidInput)
    );
}

fn pairs(list: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    list.iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value)))
        .collect()
}

fn base_of(
    platform: Platform,
    host: &[(&str, &str)],
    account: Option<&str>,
) -> Result<Vec<(OsString, OsString)>, EnvRefused> {
    BaseListEnv::new(platform, &pairs(host), account).map(|env| env.base())
}

fn names(base: &[(OsString, OsString)]) -> Vec<&str> {
    base.iter()
        .map(|(name, _)| name.to_str().expect("a test name is UTF-8"))
        .collect()
}

fn value<'a>(base: &'a [(OsString, OsString)], name: &str) -> Option<&'a OsStr> {
    base.iter()
        .find(|(have, _)| have == name)
        .map(|(_, value)| value.as_os_str())
}

/// A host env that holds every name of the Unix list, and more.
fn unix_host() -> Vec<(&'static str, &'static str)> {
    vec![
        ("PATH", "/opt/tool/bin:/usr/bin"),
        ("HOME", AGENT_HOME),
        ("USER", ACCOUNT),
        ("LOGNAME", ACCOUNT),
        ("SHELL", "/bin/zsh"),
        ("LANG", "en_US.UTF-8"),
        ("LC_ALL", "C"),
        ("LC_CTYPE", "UTF-8"),
        ("TMPDIR", "/srv/tmp"),
        ("CLAUDE_CONFIG_DIR", "/srv/claude"),
        ("NIKA_CONFIG_DIR", "/srv/nika-config"),
        ("XDG_CONFIG_HOME", "/srv/xdg-config"),
        ("XDG_STATE_HOME", "/srv/xdg-state"),
        ("XDG_RUNTIME_DIR", "/srv/run"),
    ]
}

/// A host env that holds every name of the Windows list, and more.
fn windows_host() -> Vec<(&'static str, &'static str)> {
    vec![
        ("SystemRoot", "C:\\Windows"),
        ("SystemDrive", "C:"),
        ("windir", "C:\\Windows"),
        ("ComSpec", "C:\\Windows\\System32\\cmd.exe"),
        ("PATHEXT", ".COM;.EXE;.BAT"),
        ("TEMP", "C:\\Temp"),
        ("TMP", "C:\\Temp"),
        ("USERPROFILE", "C:\\agent-home"),
        ("APPDATA", "C:\\agent-home\\Roaming"),
        ("LOCALAPPDATA", "C:\\agent-home\\Local"),
        ("USERNAME", ACCOUNT),
        ("PATH", "C:\\Windows\\System32;C:\\tools"),
        ("CLAUDE_CONFIG_DIR", "C:\\claude"),
        ("NIKA_CONFIG_DIR", "C:\\nika-config"),
        ("XDG_CONFIG_HOME", "C:\\xdg-config"),
        ("XDG_STATE_HOME", "C:\\xdg-state"),
    ]
}

#[test]
fn pos_unix_base_list_names() {
    let base = base_of(Platform::Unix, &unix_host(), Some(ACCOUNT)).unwrap();
    // The list of 10.3 Q1, then nika's own path names; `TERM` is nika's own value.
    assert_eq!(
        base,
        pairs(&[
            ("PATH", "/opt/tool/bin:/usr/bin"),
            ("HOME", AGENT_HOME),
            ("USER", ACCOUNT),
            ("LOGNAME", ACCOUNT),
            ("SHELL", "/bin/zsh"),
            ("LANG", "en_US.UTF-8"),
            ("LC_ALL", "C"),
            ("LC_CTYPE", "UTF-8"),
            ("TMPDIR", "/srv/tmp"),
            ("TERM", "xterm-256color"),
            ("CLAUDE_CONFIG_DIR", "/srv/claude"),
            ("NIKA_CONFIG_DIR", "/srv/nika-config"),
            ("XDG_CONFIG_HOME", "/srv/xdg-config"),
            ("XDG_STATE_HOME", "/srv/xdg-state"),
            ("XDG_RUNTIME_DIR", "/srv/run"),
        ])
    );
}

#[test]
fn pos_unix_base_list_leaves_out_the_names_the_host_does_not_have() {
    let base = base_of(Platform::Unix, &[("PATH", "/usr/bin")], Some(ACCOUNT)).unwrap();
    // `SHELL` and `TERM` are nika's own values, so they are there whatever the host has.
    assert_eq!(
        base,
        pairs(&[
            ("PATH", "/usr/bin"),
            ("SHELL", "/bin/sh"),
            ("TERM", "xterm-256color")
        ])
    );
}

#[test]
fn pos_unix_base_list_always_has_a_shell() {
    let shell = |host: &[(&str, &str)]| {
        let base = base_of(Platform::Unix, host, Some(ACCOUNT)).unwrap();
        value(&base, "SHELL").map(OsStr::to_owned)
    };
    assert_eq!(shell(&[]), Some(OsString::from("/bin/sh")));
    assert_eq!(shell(&[("SHELL", "")]), Some(OsString::from("/bin/sh")));
    assert_eq!(
        shell(&[("SHELL", "/bin/zsh")]),
        Some(OsString::from("/bin/zsh"))
    );
}

#[test]
fn pos_unix_term_is_the_one_nika_chose_whatever_the_host_has() {
    let base = base_of(
        Platform::Unix,
        &[("TERM", "dumb"), ("PATH", "/usr/bin")],
        None,
    )
    .unwrap();
    assert_eq!(value(&base, "TERM"), Some(OsStr::new("xterm-256color")));
    assert_eq!(base.iter().filter(|(name, _)| name == "TERM").count(), 1);
}

#[test]
fn pos_windows_base_list_names() {
    let base = base_of(Platform::Windows, &windows_host(), None).unwrap();
    // The E6 starting list of 10.3 Q1 in its order, then nika's path names and Claude's folder.
    assert_eq!(
        names(&base),
        [
            "SystemRoot",
            "SystemDrive",
            "windir",
            "ComSpec",
            "PATHEXT",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "USERNAME",
            "PATH",
            "CLAUDE_CONFIG_DIR",
            "NIKA_CONFIG_DIR",
            "XDG_CONFIG_HOME",
            "XDG_STATE_HOME",
        ]
    );
    assert_eq!(
        value(&base, "PATH"),
        Some(OsStr::new("C:\\Windows\\System32;C:\\tools"))
    );
    assert_eq!(value(&base, "USERNAME"), Some(OsStr::new(ACCOUNT)));
}

#[test]
fn neg_windows_base_list_has_no_unix_names_and_no_shell_or_term() {
    let mut host = windows_host();
    host.extend([
        ("HOME", "C:\\home"),
        ("USER", ACCOUNT),
        ("SHELL", "bash"),
        ("TERM", "xterm"),
        ("XDG_RUNTIME_DIR", "C:\\run"),
    ]);
    let base = base_of(Platform::Windows, &host, Some(ACCOUNT)).unwrap();
    for name in [
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "TERM",
        "XDG_RUNTIME_DIR",
    ] {
        assert_eq!(value(&base, name), None, "{name}");
    }
}

#[test]
fn pos_windows_names_match_without_case_and_keep_the_lists_spelling() {
    let base = base_of(
        Platform::Windows,
        &[
            ("systemroot", "C:\\Windows"),
            ("Path", "C:\\tools"),
            ("userprofile", "C:\\agent-home"),
            ("Nika_Config_Dir", "C:\\nika-config"),
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        base,
        pairs(&[
            ("SystemRoot", "C:\\Windows"),
            ("USERPROFILE", "C:\\agent-home"),
            ("PATH", "C:\\tools"),
            ("NIKA_CONFIG_DIR", "C:\\nika-config"),
        ])
    );
}

#[test]
fn neg_unix_names_are_exact() {
    let base = base_of(
        Platform::Unix,
        &[("Path", "/x"), ("home", "/y"), ("PATH", "/usr/bin")],
        None,
    )
    .unwrap();
    assert_eq!(names(&base), ["PATH", "SHELL", "TERM"]);
    assert_eq!(value(&base, "PATH"), Some(OsStr::new("/usr/bin")));
}

#[test]
fn neg_windows_base_list_without_system_root_is_refused() {
    let without: Vec<_> = windows_host()
        .into_iter()
        .filter(|(name, _)| *name != "SystemRoot")
        .collect();
    assert_eq!(
        base_of(Platform::Windows, &without, None).map(drop),
        Err(EnvRefused::NoSystemRoot)
    );
    // An empty `SystemRoot` starts nothing either.
    let mut empty = windows_host();
    empty[0] = ("SystemRoot", "");
    assert_eq!(
        base_of(Platform::Windows, &empty, None).map(drop),
        Err(EnvRefused::NoSystemRoot)
    );
    assert_eq!(
        base_of(Platform::Windows, &[], None).map(drop),
        Err(EnvRefused::NoSystemRoot)
    );
}

#[test]
fn neg_unix_base_list_does_not_need_a_system_root() {
    assert!(base_of(Platform::Unix, &[], None).is_ok());
}

#[test]
fn pos_the_list_of_this_process_holds_only_names_of_its_platform() {
    // Built from this test process's own env: only the shape is known, not the values.
    let base = BaseListEnv::from_process()
        .expect("this process has the variables it needs")
        .base();
    let list = Platform::current().names();
    assert!(
        base.iter()
            .all(|(name, _)| list.contains(&name.to_str().unwrap())),
        "{:?}",
        names(&base)
    );
    // It is the process's own env, not an empty one: `PATH` comes through as the process has it.
    let process_path = std::env::var_os("PATH");
    assert_eq!(value(&base, "PATH"), process_path.as_deref());
    if cfg!(unix) {
        assert!(value(&base, "SHELL").is_some_and(|shell| !shell.is_empty()));
        assert_eq!(value(&base, "TERM"), Some(OsStr::new("xterm-256color")));
    } else {
        assert!(value(&base, "SystemRoot").is_some());
    }
}

#[test]
fn neg_inherited_names_outside_the_list_are_dropped() {
    // A canary that looks like a secret, assembled at run time.
    let canary = format!("{}-{}", "not", "a-secret");
    for (platform, mut host) in [
        (Platform::Unix, unix_host()),
        (Platform::Windows, windows_host()),
    ] {
        host.extend([
            ("NIKA_TEST_SECRET", canary.as_str()),
            ("NIKA_AGENT_TOKEN", "x"),
            ("NIKA_HOOK_TOKEN", "x"),
            ("HISTFILE", "/srv/history"),
            ("SSH_AUTH_SOCK", "/srv/agent.sock"),
            ("ANTHROPIC_API_KEY", "x"),
        ]);
        let base = base_of(platform, &host, Some(ACCOUNT)).unwrap();
        for dropped in [
            "NIKA_TEST_SECRET",
            "NIKA_AGENT_TOKEN",
            "NIKA_HOOK_TOKEN",
            "HISTFILE",
            "SSH_AUTH_SOCK",
            "ANTHROPIC_API_KEY",
        ] {
            assert_eq!(value(&base, dropped), None, "{platform:?} {dropped}");
        }
        assert!(
            base.iter().all(|(_, have)| have != canary.as_str()),
            "{platform:?}: the canary's value was passed on"
        );
    }
}

#[test]
fn neg_user_that_does_not_match_the_account_or_is_empty_is_not_set() {
    let user_and_logname = |user: Option<&str>, logname: Option<&str>, account: Option<&str>| {
        let mut host = vec![("PATH", "/usr/bin")];
        host.extend(user.map(|user| ("USER", user)));
        host.extend(logname.map(|logname| ("LOGNAME", logname)));
        let base = base_of(Platform::Unix, &host, account).unwrap();
        let get = |name| value(&base, name).map(|v| v.to_string_lossy().into_owned());
        (get("USER"), get("LOGNAME"))
    };
    let some = |text: &str| Some(text.to_owned());
    // Both match: both passed.
    assert_eq!(
        user_and_logname(Some(ACCOUNT), Some(ACCOUNT), Some(ACCOUNT)),
        (some(ACCOUNT), some(ACCOUNT))
    );
    // Another name is not the account's: not set, never replaced by the account's own name.
    assert_eq!(
        user_and_logname(Some("someone-else"), Some("someone-else"), Some(ACCOUNT)),
        (None, None)
    );
    // Each is judged by itself.
    assert_eq!(
        user_and_logname(Some(ACCOUNT), Some("someone-else"), Some(ACCOUNT)),
        (some(ACCOUNT), None)
    );
    // Empty is never set, not even when the account is empty too.
    assert_eq!(
        user_and_logname(Some(""), Some(""), Some(ACCOUNT)),
        (None, None)
    );
    assert_eq!(user_and_logname(Some(""), Some(""), Some("")), (None, None));
    // A name is no proof when the account cannot be read, and the host's absence is no name.
    assert_eq!(
        user_and_logname(Some(ACCOUNT), Some(ACCOUNT), None),
        (None, None)
    );
    assert_eq!(user_and_logname(None, None, Some(ACCOUNT)), (None, None));
    // Case counts: names of accounts are exact on Unix.
    assert_eq!(
        user_and_logname(Some("Agent-User"), None, Some(ACCOUNT)),
        (None, None)
    );
}

/// An absolute folder on either OS, where the agent's `nika` link would be.
fn bin_dir() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from("C:\\srv\\run\\bin")
    } else {
        PathBuf::from("/srv/run/bin")
    }
}

fn os_paths(list: &[&str]) -> OsString {
    std::env::join_paths(list.iter().map(Path::new)).unwrap()
}

fn path_entries(env: &[(OsString, OsString)]) -> Vec<PathBuf> {
    let (_, path) = env
        .iter()
        .find(|(name, _)| name == "PATH")
        .expect("the env has a PATH");
    std::env::split_paths(path).collect()
}

/// A host env this OS can start a process in.
fn this_os_host() -> Vec<(OsString, OsString)> {
    if cfg!(windows) {
        pairs(&[("SystemRoot", "C:\\Windows"), ("PATH", "C:\\tool")])
    } else {
        pairs(&[("HOME", "/srv/home"), ("PATH", "/opt/tool/bin")])
    }
}

#[test]
fn pos_the_pathed_env_is_the_base_list_with_the_bin_folder_first_in_path() {
    let base = || BaseListEnv::new(Platform::current(), &this_os_host(), None).unwrap();

    let built = PathedEnv::new(base()).build(&bin_dir()).unwrap();

    assert_eq!(path_entries(&built).first(), Some(&bin_dir()));
    assert_eq!(built, agent_env(base().base(), &bin_dir()).unwrap());
}

#[test]
fn neg_the_pathed_env_refuses_a_folder_that_cannot_be_a_path_entry() {
    let base = BaseListEnv::new(Platform::current(), &this_os_host(), None).unwrap();

    assert_eq!(
        PathedEnv::new(base).build(Path::new("relative/bin")),
        Err(EnvRefused::PathDir)
    );
}

#[test]
fn neg_a_pathed_env_whose_base_could_not_be_made_refuses_every_build() {
    let env = PathedEnv {
        base: Err(EnvRefused::NoSystemRoot),
    };

    assert_eq!(env.build(&bin_dir()), Err(EnvRefused::NoSystemRoot));
}

#[test]
fn pos_the_pathed_env_of_this_process_puts_the_bin_folder_first_in_path() {
    // A process without the names of the list (a Windows one with no `SystemRoot`) is refused, and
    // that is the other test; any other has a list.
    let env = PathedEnv::of_process();

    match env.build(&bin_dir()) {
        Ok(built) => assert_eq!(path_entries(&built).first(), Some(&bin_dir())),
        Err(why) => assert_eq!(why, EnvRefused::NoSystemRoot),
    }
}

/// `path`, a Unix-style one, as a folder that is absolute on this OS.
fn abs(path: &str) -> String {
    if cfg!(windows) {
        format!("C:{}", path.replace('/', "\\"))
    } else {
        path.to_owned()
    }
}

#[test]
fn neg_a_home_that_is_not_absolute_is_left_out_and_never_filled_in() {
    for home in [".", "home", ""] {
        let base = base_of(
            Platform::Unix,
            &[("HOME", home), ("PATH", "/usr/bin")],
            Some(ACCOUNT),
        )
        .unwrap();
        assert_eq!(value(&base, "HOME"), None, "{home:?}");
        assert_eq!(names(&base), ["PATH", "SHELL", "TERM"], "{home:?}");
    }
}

#[test]
fn neg_relative_and_empty_path_entries_are_dropped() {
    let (bin, usr) = (abs("/bin"), abs("/usr/bin"));
    let cases = [
        (
            os_paths(&[&bin, "", "rel", &usr]),
            vec![bin_dir(), PathBuf::from(&bin), PathBuf::from(&usr)],
        ),
        (os_paths(&["rel", ".", "", "../up"]), vec![bin_dir()]),
    ];
    for (own, expected) in cases {
        let env = agent_env(vec![(OsString::from("PATH"), own)], &bin_dir()).unwrap();
        assert_eq!(path_entries(&env), expected);
    }
}

#[test]
fn neg_an_unset_user_stays_unset() {
    let base = base_of(Platform::Unix, &[("PATH", "/usr/bin")], Some(ACCOUNT)).unwrap();
    assert_eq!(value(&base, "USER"), None);
    assert_eq!(value(&base, "LOGNAME"), None);
}

#[test]
fn pos_path_starts_with_the_agent_bin_folder() {
    let (tool, usr) = (abs("/opt/tool/bin"), abs("/usr/bin"));
    let base = vec![
        (OsString::from("HOME"), OsString::from("/srv/agent-home")),
        (OsString::from("PATH"), os_paths(&[&tool, &usr])),
        (OsString::from("TERM"), OsString::from("xterm-256color")),
    ];
    let env = agent_env(base, &bin_dir()).unwrap();
    assert_eq!(
        path_entries(&env),
        [bin_dir(), PathBuf::from(&tool), PathBuf::from(&usr)]
    );
    // Everything else stays as it was, in its place, and `PATH` stays where it was.
    assert_eq!(names(&env), ["HOME", "PATH", "TERM"]);
    assert_eq!(value(&env, "HOME"), Some(OsStr::new("/srv/agent-home")));
    assert_eq!(value(&env, "TERM"), Some(OsStr::new("xterm-256color")));
}

#[test]
fn pos_a_base_without_a_path_gets_the_agent_bin_folder_alone() {
    let base = pairs(&[("HOME", "/srv/agent-home")]);
    let env = agent_env(base, &bin_dir()).unwrap();
    assert_eq!(names(&env), ["HOME", "PATH"]);
    assert_eq!(path_entries(&env), [bin_dir()]);
}

#[test]
fn neg_empty_entries_of_the_base_path_are_not_kept() {
    // An empty entry of a `PATH` means the current folder, which is the project's.
    for own in [os_paths(&["", &abs("/usr/bin"), ""]), OsString::new()] {
        let base = vec![(OsString::from("PATH"), own)];
        let env = agent_env(base, &bin_dir()).unwrap();
        let entries = path_entries(&env);
        assert!(
            entries.iter().all(|entry| !entry.as_os_str().is_empty()),
            "{entries:?}"
        );
        assert_eq!(entries.first(), Some(&bin_dir()));
        assert!(entries.len() <= 2, "{entries:?}");
    }
}

#[test]
fn neg_agent_bin_folder_that_holds_the_separator_is_refused() {
    let separator = if cfg!(windows) { ';' } else { ':' };
    // Absolute, so that only the separator can be what is refused.
    let folder = format!("{}{separator}other", bin_dir().display());
    assert!(Path::new(&folder).is_absolute());
    let base = vec![(OsString::from("PATH"), os_paths(&["/usr/bin"]))];
    assert_eq!(
        agent_env(base, Path::new(&folder)),
        Err(EnvRefused::PathDir)
    );
}

#[test]
fn neg_a_folder_that_holds_the_separator_or_a_quote_cannot_be_one_path_entry() {
    // The decision itself, on literal paths of each platform, so that it is the same on every host
    // OS: `is_absolute` and `join_paths` are the host's and play no part here. `join_paths` refuses
    // another character per OS (a colon on Unix, only a quote on Windows, where a `;` entry is
    // quoted and accepted), which is why the answer is not left to it.
    let cases = [
        (Platform::Unix, "/srv/run:bin"),
        (Platform::Unix, "/srv/run\"bin"),
        (Platform::Windows, "C:\\srv\\run;bin"),
        (Platform::Windows, "C:\\srv\\run\"bin"),
    ];
    for (platform, folder) in cases {
        assert!(
            platform.cannot_be_one_path_entry(Path::new(folder)),
            "{platform:?} {folder:?}"
        );
    }
}

#[test]
fn pos_a_semicolon_is_part_of_a_unix_path_entry_and_a_drive_colon_of_a_windows_one() {
    // Not over-broad: the separator is the colon on Unix and the semicolon on Windows.
    let cases = [
        (Platform::Unix, "/srv/run/bin"),
        (Platform::Unix, "/srv/run/bin;other"),
        (Platform::Windows, "C:\\srv\\run\\bin"),
    ];
    for (platform, folder) in cases {
        assert!(
            !platform.cannot_be_one_path_entry(Path::new(folder)),
            "{platform:?} {folder:?}"
        );
    }
}

#[test]
fn neg_agent_bin_folder_with_such_a_character_gives_no_env() {
    // End to end through `agent_env_on`, on a folder that is absolute on this OS, so that only the
    // character can be what is refused.
    let mut cases = vec![(Platform::Windows, ';'), (Platform::Windows, '"')];
    if cfg!(unix) {
        // Only on a Unix host: a Windows host's absolute folder holds a drive colon, which is
        // what Unix refuses. The decision for these is tested directly above.
        cases.extend([(Platform::Unix, ':'), (Platform::Unix, '"')]);
    }
    for (platform, character) in cases {
        let folder = format!("{}{character}other", bin_dir().display());
        assert!(Path::new(&folder).is_absolute());
        let base = vec![(OsString::from("PATH"), os_paths(&["/usr/bin"]))];
        assert_eq!(
            agent_env_on(platform, base, Path::new(&folder)),
            Err(EnvRefused::PathDir),
            "{platform:?} {character:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn pos_a_semicolon_in_the_agent_bin_folder_is_one_unix_path_entry() {
    // End to end, Unix hosts only (the folder is absolute there, and holds no colon).
    let folder = format!("{};other", bin_dir().display());
    let base = vec![(OsString::from("PATH"), os_paths(&["/usr/bin"]))];
    let env = agent_env_on(Platform::Unix, base, Path::new(&folder)).unwrap();
    assert_eq!(names(&env), ["PATH"]);
    assert_eq!(
        path_entries(&env),
        [PathBuf::from(&folder), PathBuf::from("/usr/bin")]
    );
}

#[test]
fn neg_agent_bin_folder_that_is_empty_or_relative_is_refused() {
    // A relative entry of a `PATH` is looked up in the current folder, which is the project's.
    for folder in ["", "bin", "./bin", "../bin"] {
        let base = vec![(OsString::from("PATH"), os_paths(&["/usr/bin"]))];
        assert_eq!(
            agent_env(base, Path::new(folder)),
            Err(EnvRefused::PathDir),
            "{folder:?}"
        );
    }
}

#[test]
fn pos_windows_replaces_a_path_entry_of_any_case_and_unix_does_not() {
    let base = || {
        vec![
            (OsString::from("Path"), os_paths(&[&abs("/tools")])),
            (OsString::from("HOME"), OsString::from("/srv/agent-home")),
        ]
    };
    let windows = agent_env_on(Platform::Windows, base(), &bin_dir()).unwrap();
    assert_eq!(names(&windows), ["PATH", "HOME"]);
    assert_eq!(
        path_entries(&windows),
        [bin_dir(), PathBuf::from(abs("/tools"))]
    );
    // On Unix `Path` is another variable: it stays, and a `PATH` is added. Only on a Unix host: a
    // Windows host's absolute folder holds a drive colon, which Unix refuses as an entry (the
    // decision is tested directly above), so this half cannot run there.
    #[cfg(unix)]
    {
        let unix = agent_env_on(Platform::Unix, base(), &bin_dir()).unwrap();
        assert_eq!(names(&unix), ["Path", "HOME", "PATH"]);
        assert_eq!(path_entries(&unix), [bin_dir()]);
    }
}

#[test]
fn neg_a_second_path_entry_is_not_kept() {
    let base = vec![
        (OsString::from("PATH"), os_paths(&[&abs("/usr/bin")])),
        (OsString::from("path"), os_paths(&[&abs("/elsewhere")])),
    ];
    let env = agent_env_on(Platform::Windows, base, &bin_dir()).unwrap();
    assert_eq!(names(&env), ["PATH"]);
    assert_eq!(
        path_entries(&env),
        [bin_dir(), PathBuf::from(abs("/usr/bin"))]
    );
}

#[test]
fn pos_untrusted_maps_to_the_domains_refusal() {
    let folder = PathBuf::from("/srv/shared");
    assert_eq!(
        BinRefused::from(Untrusted::Folder(folder.clone())),
        BinRefused::Untrusted(folder)
    );
}

#[test]
fn pos_where_there_is_no_link_the_agent_gets_the_folder_of_the_program_and_the_program() {
    let paths = exe_folder_paths(Path::new("/srv/install/nika")).unwrap();
    assert_eq!(paths.path_dir, PathBuf::from("/srv/install"));
    assert_eq!(paths.nika, PathBuf::from("/srv/install/nika"));
}

#[test]
fn neg_a_program_without_a_folder_is_refused() {
    for exe in ["nika", "", "/"] {
        assert_eq!(
            exe_folder_paths(Path::new(exe)),
            Err(BinRefused::Untrusted(PathBuf::from(exe))),
            "{exe:?}"
        );
    }
}

/// The link in `<state>/run/bin` on a real folder.
#[cfg(unix)]
mod run_bin {
    use std::fs;
    use std::io;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

    use nika_platform::paths::Paths;
    use nika_platform::testing::TempDir;
    use nika_platform::trust::{Untrusted, trusted_chain};
    use nika_platform::user::{Owner, current_owner};

    use super::super::{RunBinNika, sweep_strays};
    use crate::features::agents::domain::{AgentBin, AgentBinPaths, BinRefused};

    /// A state folder and a program in a folder of their own, in one temp folder. The temp folder
    /// is under a link on some OSes (`/var` on macOS), so the paths as given and the real ones
    /// differ: `bin` and `own_exe` are as given, `real_bin` and `real_exe` are what is on disk.
    struct Fixture {
        temp: TempDir,
        paths: Paths,
        own_exe: PathBuf,
        real_exe: PathBuf,
        bin: PathBuf,
        real_bin: PathBuf,
    }

    fn fixture() -> Fixture {
        fixture_in(&std::env::temp_dir())
    }

    /// The first of the system temp folder and the folder of this test program that passes the
    /// platform's own check: on Linux it refuses a world-writable `/tmp`.
    fn trusted_parent() -> PathBuf {
        let own = std::env::current_exe().unwrap();
        [std::env::temp_dir(), own.parent().unwrap().to_path_buf()]
            .into_iter()
            .find(|parent| trusted_chain(parent, &me()).is_ok())
            .expect("the temp folder or the test program's folder is trusted")
    }

    fn fixture_in(parent: &Path) -> Fixture {
        let temp = TempDir::new_in(parent).unwrap();
        let install = temp.path().join("install");
        fs::create_dir(&install).unwrap();
        let own_exe = install.join("nika");
        fs::write(&own_exe, b"x").unwrap();
        let real_exe = fs::canonicalize(&own_exe).unwrap();
        let state = temp.path().join("state").join("nika");
        let run = state.join("run");
        let real_bin = fs::canonicalize(temp.path())
            .unwrap()
            .join("state")
            .join("nika")
            .join("run")
            .join("bin");
        let paths = Paths {
            config: temp.path().join("config").join("nika"),
            state,
            run: run.clone(),
        };
        Fixture {
            temp,
            paths,
            own_exe,
            real_exe,
            bin: run.join("bin"),
            real_bin,
        }
    }

    fn me() -> Owner {
        current_owner().unwrap()
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "it stands in for the platform's check, whose type it must have"
    )]
    fn trusts_everything(_: &Path, _: &Owner) -> Result<(), Untrusted> {
        Ok(())
    }

    fn refuses_the_bin_folder(path: &Path, _: &Owner) -> Result<(), Untrusted> {
        if path.ends_with("run/bin") {
            Err(Untrusted::Folder(path.to_path_buf()))
        } else {
            Ok(())
        }
    }

    fn refuses_the_program(path: &Path, _: &Owner) -> Result<(), Untrusted> {
        if path.ends_with("install/nika") {
            Err(Untrusted::Folder(path.to_path_buf()))
        } else {
            Ok(())
        }
    }

    /// Trusts a path only when it is its own real path: it holds no link, so what is checked is
    /// what an agent would use.
    fn trusts_only_real_paths(path: &Path, _: &Owner) -> Result<(), Untrusted> {
        match fs::canonicalize(path) {
            Ok(real) if real == path => Ok(()),
            _ => Err(Untrusted::Folder(path.to_path_buf())),
        }
    }

    fn adapter(f: &Fixture, trust: fn(&Path, &Owner) -> Result<(), Untrusted>) -> RunBinNika {
        RunBinNika::new(f.paths.clone(), f.own_exe.clone(), me()).with_trust(trust)
    }

    fn entries(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// The lines the adapter logs, as the log writes them after the time.
    type Lines = Arc<Mutex<Vec<String>>>;

    /// `bin` with a log that collects its lines.
    fn logging(bin: RunBinNika) -> (RunBinNika, Lines) {
        let lines = Lines::default();
        let sink = Arc::clone(&lines);
        let bin = bin.with_log(Arc::new(move |event| {
            sink.lock().unwrap().push(event.to_string());
        }));
        (bin, lines)
    }

    /// A named pipe: something that is neither a file, a link nor a folder.
    fn make_fifo(path: &Path) {
        let made = Command::new("mkfifo").arg(path).status().unwrap();
        assert!(made.success(), "mkfifo: {made:?}");
    }

    #[test]
    fn pos_strays_that_can_be_unlinked_are_removed_and_nothing_they_point_to_is_touched() {
        // T5-8, S5: the folder is first in an agent's `PATH`, so anything but the link in it
        // could stand in for a command.
        let f = fixture();
        fs::create_dir_all(&f.bin).unwrap();
        let outside = f.temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep"), b"x").unwrap();
        fs::write(f.bin.join("git"), b"x").unwrap();
        symlink(outside.join("keep"), f.bin.join("ls")).unwrap();
        symlink(&outside, f.bin.join("elsewhere")).unwrap();
        symlink(outside.join("gone"), f.bin.join("dangling")).unwrap();
        // What an earlier spawn that died between its two steps would have left.
        symlink(&f.real_exe, f.bin.join(".nika.0123456789abcdef.tmp")).unwrap();
        let (bin, lines) = logging(adapter(&f, trusts_everything));

        assert!(bin.paths().is_ok());

        assert_eq!(entries(&f.bin), ["nika"]);
        assert_eq!(fs::read_link(f.bin.join("nika")).unwrap(), f.real_exe);
        // A link is unlinked, never followed: what it pointed to stays.
        assert_eq!(entries(&outside), ["keep"]);
        assert_eq!(*lines.lock().unwrap(), ["run_bin_swept removed=5 left=0"]);

        // A folder that holds only the link has nothing to say.
        assert!(bin.paths().is_ok());
        assert_eq!(lines.lock().unwrap().len(), 1);
    }

    #[test]
    fn neg_a_folder_and_a_pipe_among_the_strays_are_left_counted_and_do_not_stop_the_spawn() {
        // Neither can stand in for a command, and a folder may hold what is not nika's to delete.
        let f = fixture();
        fs::create_dir_all(f.bin.join("tool").join("inside")).unwrap();
        make_fifo(&f.bin.join("pipe"));
        fs::write(f.bin.join("script"), b"x").unwrap();
        let (bin, lines) = logging(adapter(&f, trusts_everything));

        assert!(bin.paths().is_ok());

        assert_eq!(entries(&f.bin), ["nika", "pipe", "tool"]);
        assert!(f.bin.join("tool").join("inside").is_dir());
        assert_eq!(*lines.lock().unwrap(), ["run_bin_swept removed=1 left=2"]);
    }

    #[test]
    fn neg_a_stray_that_cannot_be_unlinked_makes_the_sweep_fail_with_io_and_stays() {
        if matches!(me(), Owner::Uid(0)) {
            return; // root can unlink in a folder it cannot write
        }
        let f = fixture();
        fs::create_dir_all(&f.bin).unwrap();
        fs::write(f.bin.join("git"), b"x").unwrap();
        fs::set_permissions(&f.bin, fs::Permissions::from_mode(0o500)).unwrap();
        let swept = sweep_strays(&f.bin);
        fs::set_permissions(&f.bin, fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(swept, Err(BinRefused::Io(io::ErrorKind::PermissionDenied)));
        assert_eq!(entries(&f.bin), ["git"]);
    }

    #[test]
    fn pos_spawns_at_the_same_time_neither_lose_their_link_nor_remove_each_others_temp_link() {
        // One thread takes the link away again and again, so each spawn has to make it, and the
        // sweep of one must not remove the link another is about to rename.
        let f = fixture();
        let bin = Arc::new(adapter(&f, trusts_everything));
        let link = f.bin.join("nika");
        assert!(bin.paths().is_ok());
        let stop = Arc::new(AtomicBool::new(false));
        let saboteur = {
            let (stop, link) = (Arc::clone(&stop), link.clone());
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let _ = fs::remove_file(&link);
                    thread::yield_now();
                }
            })
        };
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let bin = Arc::clone(&bin);
                thread::spawn(move || (0..200).map(|_| bin.paths()).collect::<Vec<_>>())
            })
            .collect();
        for worker in workers {
            for outcome in worker.join().unwrap() {
                assert!(outcome.is_ok(), "{outcome:?}");
            }
        }
        stop.store(true, Ordering::Relaxed);
        saboteur.join().unwrap();

        assert!(bin.paths().is_ok());
        assert_eq!(entries(&f.bin), ["nika"]);
        assert_eq!(fs::read_link(&link).unwrap(), f.real_exe);
    }

    #[test]
    fn pos_run_bin_holds_one_link_to_nika() {
        let f = fixture();
        let bin = adapter(&f, trusts_everything);
        // The agent gets the folder and the link as they are on disk, with no link in the way.
        let want = AgentBinPaths {
            path_dir: f.real_bin.clone(),
            nika: f.real_bin.join("nika"),
        };
        assert_eq!(bin.paths(), Ok(want.clone()));
        assert_eq!(entries(&f.bin), ["nika"]);
        assert_eq!(fs::read_link(&want.nika).unwrap(), f.real_exe);
        // The folder is private to the user (rule 11).
        assert_eq!(
            fs::metadata(&f.bin).unwrap().permissions().mode() & 0o777,
            0o700
        );
        // The next spawn finds it as it is.
        assert_eq!(bin.paths(), Ok(want));
        assert_eq!(entries(&f.bin), ["nika"]);
        assert_eq!(fs::read_link(f.bin.join("nika")).unwrap(), f.real_exe);
    }

    #[test]
    fn pos_paths_given_through_links_reach_the_agent_as_their_real_paths() {
        // `run` is reached through a link and the program is a link to the real one: the check
        // sees the real paths, the link leads to the real program and the agent is handed the
        // real folder, so a swap of either link by someone who can write there changes nothing.
        let f = fixture();
        let real_run = f.temp.path().join("real-run");
        fs::create_dir(&real_run).unwrap();
        let run_link = f.temp.path().join("run-link");
        symlink(&real_run, &run_link).unwrap();
        let exe_link = f.temp.path().join("nika-link");
        symlink(&f.own_exe, &exe_link).unwrap();
        let paths = Paths {
            config: f.paths.config.clone(),
            state: f.paths.state.clone(),
            run: run_link,
        };
        let bin = RunBinNika::new(paths, exe_link, me()).with_trust(trusts_only_real_paths);

        let real_dir = fs::canonicalize(&real_run).unwrap().join("bin");
        let want = AgentBinPaths {
            path_dir: real_dir.clone(),
            nika: real_dir.join("nika"),
        };
        assert_eq!(bin.paths(), Ok(want.clone()));
        assert_eq!(fs::read_link(&want.nika).unwrap(), f.real_exe);
        assert_eq!(entries(&real_dir), ["nika"]);
    }

    #[test]
    fn neg_a_program_that_does_not_resolve_is_refused_before_anything_is_made() {
        let f = fixture();
        let missing = f.own_exe.with_file_name("gone");
        let bin =
            RunBinNika::new(f.paths.clone(), missing.clone(), me()).with_trust(trusts_everything);
        assert_eq!(bin.paths(), Err(BinRefused::Untrusted(missing)));
        assert!(!f.bin.exists());
    }

    #[test]
    fn pos_a_link_that_points_elsewhere_is_rebuilt() {
        let f = fixture();
        fs::create_dir_all(&f.bin).unwrap();
        let stale = f.own_exe.with_file_name("older-nika");
        fs::write(&stale, b"x").unwrap();
        symlink(&stale, f.bin.join("nika")).unwrap();
        assert!(adapter(&f, trusts_everything).paths().is_ok());
        assert_eq!(fs::read_link(f.bin.join("nika")).unwrap(), f.real_exe);
        assert_eq!(entries(&f.bin), ["nika"]);
    }

    #[test]
    fn pos_a_link_that_leads_nowhere_is_rebuilt() {
        let f = fixture();
        fs::create_dir_all(&f.bin).unwrap();
        symlink(f.own_exe.with_file_name("gone"), f.bin.join("nika")).unwrap();
        assert!(adapter(&f, trusts_everything).paths().is_ok());
        assert_eq!(fs::read_link(f.bin.join("nika")).unwrap(), f.real_exe);
    }

    #[test]
    fn neg_a_folder_where_the_link_goes_is_refused_and_leaves_nothing_behind() {
        let f = fixture();
        fs::create_dir_all(f.bin.join("nika").join("inside")).unwrap();
        let refused = adapter(&f, trusts_everything).paths();
        assert!(matches!(refused, Err(BinRefused::Io(_))), "{refused:?}");
        assert_eq!(entries(&f.bin), ["nika"]);
        assert!(f.bin.join("nika").is_dir());
    }

    #[test]
    fn neg_untrusted_nika_folder_refuses_spawn() {
        let f = fixture();
        let refused = adapter(&f, refuses_the_bin_folder).paths();
        // The folder is named as it is on disk, which is what was judged.
        assert_eq!(refused, Err(BinRefused::Untrusted(f.real_bin.clone())));
        // No link was made in a folder that cannot be trusted.
        assert_eq!(entries(&f.bin), Vec::<String>::new());
    }

    #[test]
    fn neg_untrusted_program_refuses_spawn_before_anything_is_made() {
        let f = fixture();
        let refused = adapter(&f, refuses_the_program).paths();
        assert_eq!(refused, Err(BinRefused::Untrusted(f.real_exe.clone())));
        assert!(!f.bin.exists());
    }

    #[test]
    fn neg_bin_folder_of_another_user_refuses_spawn() {
        let f = fixture();
        let Owner::Uid(uid) = me() else {
            unreachable!("a Unix owner is a user id");
        };
        let other = Owner::Uid(uid + 1);
        let bin = RunBinNika::new(f.paths.clone(), f.own_exe.clone(), other)
            .with_trust(trusts_everything);
        assert_eq!(bin.paths(), Err(BinRefused::Untrusted(f.bin.clone())));
        assert_eq!(entries(&f.bin), Vec::<String>::new());
    }

    #[test]
    fn neg_the_real_check_refuses_a_world_writable_state_folder() {
        let f = fixture_in(&trusted_parent());
        fs::create_dir_all(&f.paths.run).unwrap();
        fs::set_permissions(&f.paths.run, fs::Permissions::from_mode(0o777)).unwrap();
        // Not `with_trust`: the platform's own check decides.
        let bin = RunBinNika::new(f.paths.clone(), f.own_exe.clone(), me());
        // The run folder is the one that is refused, named as it is on disk.
        let run = fs::canonicalize(&f.paths.run).unwrap();
        assert_eq!(bin.paths(), Err(BinRefused::Untrusted(run)));
        assert!(!f.bin.join("nika").exists());
    }

    #[test]
    fn neg_a_run_folder_that_is_a_file_cannot_hold_the_link() {
        let f = fixture();
        fs::create_dir_all(f.paths.run.parent().unwrap()).unwrap();
        fs::write(&f.paths.run, b"x").unwrap();
        let refused = adapter(&f, trusts_everything).paths();
        assert!(matches!(refused, Err(BinRefused::Io(_))), "{refused:?}");
    }
}

/// Where there is no link, through the adapter itself and the real check. Runs only on Windows
/// (CI).
#[cfg(windows)]
mod no_link {
    use std::fs;
    use std::path::{Path, PathBuf};

    use nika_platform::paths::{Paths, real_path};
    use nika_platform::testing::TempDir;
    use nika_platform::testing::windows::{grant_to_everyone, make_junction};
    use nika_platform::user::current_owner;

    use super::super::RunBinNika;
    use crate::features::agents::domain::{AgentBin, AgentBinPaths, BinRefused};

    /// A temp folder, its real path, and `real\nika.exe` below it.
    fn install() -> (TempDir, PathBuf) {
        let tmp = TempDir::new().unwrap();
        let root = real_path(tmp.path()).unwrap();
        fs::create_dir(root.join("real")).unwrap();
        fs::write(root.join("real").join("nika.exe"), b"x").unwrap();
        (tmp, root)
    }

    fn paths_below(root: &Path) -> Paths {
        let state = root.join("state");
        Paths {
            config: root.join("config"),
            run: state.join("run"),
            state,
        }
    }

    fn adapter(root: &Path, own_exe: PathBuf) -> RunBinNika {
        RunBinNika::new(paths_below(root), own_exe, current_owner().unwrap())
    }

    #[test]
    fn pos_windows_run_bin_hands_on_the_real_exe_through_a_junction() {
        let (_tmp, root) = install();
        make_junction(&root.join("j"), &root.join("real")).unwrap();
        let real = root.join("real").join("nika.exe");

        let paths = adapter(&root, root.join("j").join("nika.exe")).paths();

        assert_eq!(
            paths,
            Ok(AgentBinPaths {
                path_dir: root.join("real"),
                nika: real.clone(),
            })
        );
        assert!(!real.to_str().unwrap().starts_with(r"\\?\"));
        assert!(!paths_below(&root).run.exists(), "nothing is made");
    }

    #[test]
    fn neg_windows_run_bin_refuses_an_untrusted_exe_folder() {
        const DELETE: u32 = 0x0001_0000;
        let (_tmp, root) = install();
        let folder = root.join("real");
        grant_to_everyone(&folder, DELETE).unwrap();

        let refused = adapter(&root, folder.join("nika.exe")).paths();

        assert_eq!(refused, Err(BinRefused::Untrusted(folder)));
    }

    #[test]
    fn neg_windows_run_bin_refuses_a_program_that_does_not_resolve() {
        let (_tmp, root) = install();
        let gone = root.join("real").join("gone.exe");

        let refused = adapter(&root, gone.clone()).paths();

        assert_eq!(refused, Err(BinRefused::Untrusted(gone)));
    }
}
