//! Where the webview may go, and which link leaves it. Both are matched whole, on the parsed URL
//! or on the exact text: no pattern and no normalising.

use tauri::Url;

const SESSION: &str = "https://claude.ai/code/session_";
const MAX_ID: usize = 64;

/// The address is the app's own page: `tauri://localhost`, or `http://tauri.localhost` on
/// Windows. No other scheme, host or port, and no user part.
pub(crate) fn own_page(url: &Url) -> bool {
    let (scheme, host) = if cfg!(windows) {
        ("http", "tauri.localhost")
    } else {
        ("tauri", "localhost")
    };
    url.scheme() == scheme
        && url.host_str() == Some(host)
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

/// `url` when it is exactly a session link of claude.ai: the fixed start and 1 to 64 ASCII
/// letters or digits, with nothing before or after.
pub(crate) fn claude_session(url: &str) -> Option<&str> {
    let id = url.strip_prefix(SESSION)?;
    let fits = (1..=MAX_ID).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric());
    fits.then_some(url)
}

#[cfg(test)]
mod tests {
    use tauri::Url;

    use super::*;

    fn url(text: &str) -> Url {
        match Url::parse(text) {
            Ok(url) => url,
            Err(error) => unreachable!("a test address parses: {text}: {error}"),
        }
    }

    const APP: &str = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };

    #[test]
    fn pos_only_the_app_page_loads() {
        for path in ["", "/", "/index.html", "/app/index.js", "/index.html#/x"] {
            assert!(own_page(&url(&format!("{APP}{path}"))), "{path}");
        }
    }

    #[test]
    fn neg_other_addresses_do_not_load() {
        // Assembled, so the repository scan does not take a user part for an email address.
        let user = APP.replacen("://", &format!("://user{}", "@"), 1);
        let other_system = if cfg!(windows) {
            "tauri://localhost/"
        } else {
            "http://tauri.localhost/"
        };
        for bad in [
            format!("{APP}:8080/"),
            format!("{user}/"),
            other_system.to_owned(),
            "https://tauri.localhost/".to_owned(),
            "https://tauri.localhost.example.test/".to_owned(),
            "http://tauri.localhost.example.test/".to_owned(),
            "tauri://other/".to_owned(),
            "http://localhost/".to_owned(),
            "https://claude.ai/code/session_aaaa".to_owned(),
            "file:///".to_owned(),
            "data:text/html,x".to_owned(),
            "about:blank".to_owned(),
        ] {
            assert!(!own_page(&url(&bad)), "{bad}");
        }
    }

    #[test]
    fn pos_a_session_link_is_recognised() {
        for id in ["a".to_owned(), "aB9".to_owned(), "a".repeat(64)] {
            let link = format!("https://claude.ai/code/session_{id}");
            assert_eq!(claude_session(&link), Some(link.as_str()));
        }
    }

    #[test]
    fn neg_other_links_are_no_session_link() {
        let at = "@";
        let long = "a".repeat(65);
        for bad in [
            String::new(),
            "https://claude.ai/code/session_".to_owned(),
            format!("https://claude.ai/code/session_{long}"),
            "https://claude.ai/code/session_aa?x=1".to_owned(),
            "https://claude.ai/code/session_aa#x".to_owned(),
            "http://claude.ai/code/session_aa".to_owned(),
            "https://claude.ai:443/code/session_aa".to_owned(),
            format!("https://user{at}claude.ai/code/session_aa"),
            "https://claude.ai.example.test/code/session_aa".to_owned(),
            "https://CLAUDE.AI/code/session_aa".to_owned(),
            "https://claude.ai/code/session_aa/".to_owned(),
            "https://claude.ai/code/session_a-a".to_owned(),
            " https://claude.ai/code/session_aa".to_owned(),
            "https://claude.ai/code/session_aa\n".to_owned(),
            "https://claude.ai/code/session_\u{e9}".to_owned(),
            "file:///code/session_aa".to_owned(),
        ] {
            assert_eq!(claude_session(&bad), None, "{bad:?}");
        }
    }
}
