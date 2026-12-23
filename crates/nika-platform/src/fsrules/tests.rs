//! Tests of the path rules. They are pure, so every rule runs for both `NameRules` on every OS.

use super::{
    NameRules, check_built_path, check_data_name, check_rel_path, folder_mode_verdict,
    is_drive_path, is_network_path, key_text, new_file_mode, owner_verdict,
};
use crate::paths::project_key_of_text;
use crate::private_fs::FsError;

use NameRules::{Unix, Windows};

const SID_USER: &str = "S-1-5-21-1111111111-1111111111-1111111111-1001";
const SID_ADMINS: &str = "S-1-5-32-544";
const SID_OTHER: &str = "S-1-5-21-1111111111-1111111111-1111111111-1002";

#[test]
fn pos_data_names() {
    for n in [
        "orchestration.md",
        "settings.local.json",
        ".gitignore",
        "a b",
        "CONSOLE.md",
        "com10",
        "x~a",
    ] {
        assert_eq!(check_data_name(n, Windows), Ok(()), "{n}");
        assert_eq!(check_data_name(n, Unix), Ok(()), "{n}");
    }
}

#[test]
fn neg_data_names_everywhere() {
    for n in ["", ".", "..", "a/b", "a\\b", "a\0b", &"a".repeat(256)] {
        for r in [Unix, Windows] {
            assert_eq!(check_data_name(n, r), Err(FsError::BadName), "{n:?}");
        }
    }
}

#[test]
fn neg_windows_data_names() {
    for n in [
        "CON",
        "con.md",
        "Con .txt",
        "NUL.tar.gz",
        "COM1.md",
        "lpt9",
        "COM\u{b9}",
        "CONIN$",
        "a:b",
        "x.md.",
        "x.md ",
        "ORCHES~1.MD",
        "a<b",
        "a|b",
        "a?b",
        "a*b",
        "a\"b",
        "a\u{1}b",
    ] {
        assert_eq!(check_data_name(n, Windows), Err(FsError::BadName), "{n:?}");
    }
    assert_eq!(check_data_name("x.md.", Unix), Ok(()));
    assert_eq!(check_data_name("a:b", Unix), Ok(()));
}

#[test]
fn neg_every_windows_device_name_is_refused() {
    let numbered = ["COM", "LPT"].into_iter().flat_map(|port| {
        "0123456789\u{b9}\u{b2}\u{b3}"
            .chars()
            .map(move |digit| format!("{port}{digit}"))
    });
    let named = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    for device in named.into_iter().map(str::to_owned).chain(numbered) {
        for name in [device.to_lowercase(), format!("{device}.md")] {
            assert_eq!(
                check_data_name(&name, Windows),
                Err(FsError::BadName),
                "{name}"
            );
            assert_eq!(check_data_name(&name, Unix), Ok(()), "{name}");
        }
    }
}

#[test]
fn neg_a_greater_than_sign_is_no_part_of_a_windows_name() {
    assert_eq!(check_data_name("a>b", Windows), Err(FsError::BadName));
    assert_eq!(check_data_name("a>b", Unix), Ok(()));
}

#[test]
fn neg_a_drive_path_is_no_network_path() {
    for path in [r"C:\work", r"\\?\C:\work"] {
        assert!(!is_network_path(path, Windows), "{path}");
    }
}

#[test]
fn pos_only_a_drive_path_is_one_on_windows_and_every_text_is_on_unix() {
    let cases = [
        (r"C:\w", true),
        ("c:/w", true),
        (r"\\?\C:\w", true),
        (r"\\srv\x", false),
        ("//srv/x", false),
        (r"\\?\UNC\srv\x", false),
        (r"\??\UNC\srv\x", false),
        ("/??/UNC/srv/x", false),
        (r"\??\C:\w", false),
        (r"\\.\C:\w", false),
        (r"\\?\GLOBALROOT\x", false),
        ("//?/C:/w", false),
        ("//?/C:/../UNC/srv/x", false),
        (r"\\?/C:\..\UNC\srv\x", false),
        (r"/\?\C:\w", false),
        (r"\w", false),
        ("C:w", false),
        ("", false),
    ];
    for (path, drive) in cases {
        assert_eq!(is_drive_path(path, Windows), drive, "{path}");
        assert!(is_drive_path(path, Unix), "{path}");
    }
}

#[test]
fn neg_built_path_refuses_a_question_mark() {
    for path in [r"\??\UNC\srv\x", "/??/UNC/srv/x", r"\??\C:\w", r"C:\w\a?b"] {
        assert_eq!(
            check_built_path(path, Windows),
            Err(FsError::BadName),
            "{path}"
        );
        assert_eq!(check_built_path(path, Unix), Ok(()), "{path}");
    }
}

#[test]
fn pos_rel_paths() {
    assert_eq!(
        check_rel_path(".claude/settings.local.json", Windows),
        Ok(vec![".claude", "settings.local.json"])
    );
}

#[test]
fn neg_rel_paths() {
    for p in [
        "",
        "/abs",
        "a//b",
        "./a",
        "a/../b",
        "a/",
        "C:x",
        "\\\\srv\\x",
        "rules/CON.md",
    ] {
        assert_eq!(check_rel_path(p, Windows), Err(FsError::BadName), "{p}");
    }
}

#[test]
fn neg_windows_built_paths() {
    assert_eq!(
        check_built_path(r"C:\work\f.txt:hidden", Windows),
        Err(FsError::BadName)
    );
    assert_eq!(
        check_built_path(&format!(r"C:\{}", "a".repeat(257)), Windows),
        Err(FsError::BadName)
    );
    assert_eq!(
        check_built_path(r"\\?\C:\work", Windows),
        Err(FsError::BadName)
    );
    assert_eq!(check_built_path(r"C:\work\f.txt", Windows), Ok(()));
    assert_eq!(check_built_path("/w/f.txt:x", Unix), Ok(()));
}

#[test]
fn pos_length_limits_are_inclusive() {
    for r in [Unix, Windows] {
        assert_eq!(check_data_name(&"a".repeat(255), r), Ok(()));
    }
    let longest = format!(r"C:\{}", "a".repeat(256));
    assert_eq!(check_built_path(&longest, Windows), Ok(()));
}

#[test]
fn neg_built_path_refuses_two_leading_slashes_of_either_kind() {
    for path in ["//srv/share/x", "//?/C:/x", r"/\srv\x", r"\/srv\x"] {
        assert_eq!(
            check_built_path(path, Windows),
            Err(FsError::BadName),
            "{path}"
        );
        assert_eq!(check_built_path(path, Unix), Ok(()), "{path}");
    }
}

#[test]
fn neg_built_path_refuses_parts_windows_would_read_as_another_name() {
    for path in [
        r"C:\work\demo.\f.txt",
        r"C:\work\demo \f",
        r"C:\work\NUL\f",
        r"C:\work\com1.txt",
        "C:/work/aux.d/f",
        "C:/work/demo./f",
        r"C:\work\f ",
    ] {
        assert_eq!(
            check_built_path(path, Windows),
            Err(FsError::BadName),
            "{path}"
        );
        assert_eq!(check_built_path(path, Unix), Ok(()), "{path}");
    }
}

#[test]
fn pos_built_path_keeps_short_forms_and_dotted_names() {
    for path in [r"C:\work\DEMO~1\f", r"C:\work\.claude\a.b.md", r"C:\work\"] {
        assert_eq!(check_built_path(path, Windows), Ok(()), "{path}");
    }
}

#[test]
fn neg_built_path_length_is_counted_in_utf16_units() {
    // U+1F600 is 1 char, 2 UTF-16 units and 4 bytes.
    let of = |ascii: usize| format!("C:\\\u{1F600}{}", "a".repeat(ascii));
    assert_eq!(check_built_path(&of(254), Windows), Ok(()));
    assert_eq!(check_built_path(&of(255), Windows), Err(FsError::BadName));
}

#[test]
fn pos_windows_key_text_folds_case_and_the_verbatim_prefix() {
    for t in [r"C:\Work\Demo", r"c:\work\demo", r"\\?\C:\Work\Demo"] {
        assert_eq!(key_text(t, Windows), r"c:\work\demo");
    }
    assert_eq!(
        project_key_of_text(&key_text(r"C:\Work\Demo", Windows)).as_str(),
        "28657313b6abe2e2"
    );
    assert_eq!(key_text(r"\\?\UNC\srv\share\x", Windows), r"\\srv\share\x");
    assert!(is_network_path(r"\\?\UNC\srv\share", Windows));
}

#[test]
fn pos_unix_key_is_the_0x_key() {
    assert_eq!(key_text("/work/Demo", Unix), "/work/Demo");
    assert_eq!(
        project_key_of_text("/work/demo").as_str(),
        "111b1182b4b056ca"
    );
    assert_eq!(
        project_key_of_text("/work/Demo").as_str(),
        "b31eeb685b5e1ae5"
    );
    assert!(!is_network_path("//srv/x", Unix));
}

#[test]
fn pos_folder_modes() {
    assert_eq!(
        folder_mode_verdict(0o755, 20, Some(20), false, true),
        Ok(())
    );
    assert_eq!(folder_mode_verdict(0o775, 20, Some(20), true, true), Ok(()));
}

#[test]
fn neg_folder_modes() {
    let loose = Err(FsError::LooseMode);
    assert_eq!(folder_mode_verdict(0o775, 21, Some(20), true, true), loose);
    assert_eq!(folder_mode_verdict(0o775, 20, Some(20), false, true), loose);
    assert_eq!(folder_mode_verdict(0o775, 20, None, true, true), loose);
    // nika's own folders stay strict
    assert_eq!(folder_mode_verdict(0o775, 20, Some(20), true, false), loose);
    for m in [0o777, 0o757] {
        assert_eq!(folder_mode_verdict(m, 20, Some(20), true, true), loose);
    }
}

#[test]
fn pos_new_file_modes() {
    assert_eq!(new_file_mode(None, true), 0o600);
    assert_eq!(new_file_mode(None, false), 0o644);
    assert_eq!(new_file_mode(Some(0o100_666), false), 0o644);
    assert_eq!(new_file_mode(Some(0o640), true), 0o640);
}

// owner_verdict(file_owner, want, process_user, default_owner)
#[test]
fn pos_owner_verdict() {
    assert!(owner_verdict(SID_USER, SID_USER, SID_USER, SID_USER));
    assert!(owner_verdict(SID_ADMINS, SID_USER, SID_USER, SID_ADMINS));
}

#[test]
fn neg_owner_verdict_refuses_an_elevated_made_file_when_nika_is_not_elevated() {
    assert!(!owner_verdict(SID_ADMINS, SID_USER, SID_USER, SID_USER));
    assert!(!owner_verdict(SID_OTHER, SID_USER, SID_USER, SID_ADMINS));
}

#[test]
fn neg_default_owner_does_not_count_for_another_user() {
    // elevated nika, an Administrators-owned file, another wanted owner
    assert!(!owner_verdict(SID_ADMINS, SID_OTHER, SID_USER, SID_ADMINS));
    // that owner's own file still counts
    assert!(owner_verdict(SID_OTHER, SID_OTHER, SID_USER, SID_ADMINS));
}
