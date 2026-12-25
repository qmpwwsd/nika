//! What the app checks before it starts.

use std::ffi::{OsStr, OsString};

/// The arguments of `WebView2`. wry drops its own defaults when an app gives arguments. These
/// repeat its `--disable-features` default and leave out
/// `--autoplay-policy=no-user-gesture-required`, which wry adds by itself: the page plays no
/// media. Look again when the pin of wry moves.
pub(crate) const WEBVIEW2_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";

/// The variable, or family of variables, through which `names` would load other code into the
/// app or its webview.
pub(crate) fn injected(mut names: impl Iterator<Item = OsString>) -> Option<&'static str> {
    names.find_map(|name| loader_variable(&name))
}

fn loader_variable(name: &OsStr) -> Option<&'static str> {
    let mut name = name.as_encoded_bytes().to_vec();
    // Windows reads these names without case.
    if cfg!(windows) {
        name.make_ascii_uppercase();
    }
    match name.as_slice() {
        b"LD_PRELOAD" => Some("LD_PRELOAD"),
        b"LD_LIBRARY_PATH" => Some("LD_LIBRARY_PATH"),
        b"LD_AUDIT" => Some("LD_AUDIT"),
        // WebKitGTK: folders it takes a program or a library from, and its debugging servers.
        // Whole names only: users set other `WEBKIT_*` ones for graphics faults.
        b"WEBKIT_EXEC_PATH" => Some("WEBKIT_EXEC_PATH"),
        b"WEBKIT_INJECTED_BUNDLE_PATH" => Some("WEBKIT_INJECTED_BUNDLE_PATH"),
        b"WEBKIT_INSPECTOR_SERVER" => Some("WEBKIT_INSPECTOR_SERVER"),
        b"WEBKIT_INSPECTOR_HTTP_SERVER" => Some("WEBKIT_INSPECTOR_HTTP_SERVER"),
        _ if name.starts_with(b"DYLD_") => Some("DYLD_*"),
        _ if name.starts_with(b"WEBVIEW2_") => Some("WEBVIEW2_*"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    fn found(name: &str) -> Option<&'static str> {
        injected([OsString::from(name)].into_iter())
    }

    #[test]
    fn neg_each_loader_variable_is_found() {
        for (name, wanted) in [
            ("DYLD_INSERT_LIBRARIES", "DYLD_*"),
            ("DYLD_FALLBACK_LIBRARY_PATH", "DYLD_*"),
            ("LD_PRELOAD", "LD_PRELOAD"),
            ("LD_LIBRARY_PATH", "LD_LIBRARY_PATH"),
            ("LD_AUDIT", "LD_AUDIT"),
            ("WEBVIEW2_USER_DATA_FOLDER", "WEBVIEW2_*"),
        ] {
            assert_eq!(found(name), Some(wanted), "{name}");
        }
        let among_others = ["PATH", "LD_PRELOAD"].map(OsString::from);
        assert_eq!(injected(among_others.into_iter()), Some("LD_PRELOAD"));
    }

    #[test]
    fn neg_each_webview_variable_of_linux_is_found_by_its_whole_name() {
        for name in [
            "WEBKIT_EXEC_PATH",
            "WEBKIT_INJECTED_BUNDLE_PATH",
            "WEBKIT_INSPECTOR_SERVER",
            "WEBKIT_INSPECTOR_HTTP_SERVER",
        ] {
            assert_eq!(found(name), Some(name), "{name}");
        }
    }

    /// Users set these for graphics faults, so there is no `WEBKIT_*` rule.
    #[test]
    fn pos_other_webkit_variables_pass() {
        for name in [
            "WEBKIT_DISABLE_DMABUF_RENDERER",
            "WEBKIT_DISABLE_COMPOSITING_MODE",
            "WEBKIT_EXEC_PATH_OLD",
        ] {
            assert_eq!(found(name), None, "{name}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn neg_a_variable_in_small_letters_is_found_on_windows() {
        assert_eq!(found("webview2_x"), Some("WEBVIEW2_*"));
        assert_eq!(found("Dyld_x"), Some("DYLD_*"));
    }

    #[cfg(not(windows))]
    #[test]
    fn pos_names_in_small_letters_are_other_variables() {
        assert_eq!(found("webview2_x"), None);
        assert_eq!(found("ld_preload"), None);
    }

    #[test]
    fn pos_ordinary_variables_pass() {
        let names = [
            "PATH",
            "HOME",
            "LD_LIBRARY_PATH_OLD",
            "MY_DYLD_X",
            "WEBVIEW",
        ];
        assert_eq!(injected(names.map(OsString::from).into_iter()), None);
    }

    #[test]
    fn pos_the_webview2_arguments_keep_the_disabled_features_and_no_autoplay() {
        assert_eq!(
            WEBVIEW2_ARGS,
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"
        );
        assert!(!WEBVIEW2_ARGS.contains("autoplay"));
    }

    #[test]
    fn neg_no_devtools_feature() {
        for manifest in [
            include_str!("../Cargo.toml"),
            include_str!("../../../Cargo.toml"),
        ] {
            assert!(!manifest.contains("devtools"));
        }
    }
}
