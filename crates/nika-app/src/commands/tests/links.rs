//! `open_link`: what reaches the system's browser.

use super::*;

fn open(url: &str, opener: &Arc<Recorded>) -> (Result<Value, String>, Vec<String>) {
    let app = app_with(shell_over(Arc::clone(opener)));
    let window = window_of(&app, "main");
    let answer = send(&window, APP_URL, "open_link", json!({ "url": url }));
    let links = opener.links.lock().map(|links| links.clone());
    (answer, links.unwrap_or_default())
}

#[test]
fn neg_a_refused_link_never_reaches_the_opener() {
    let long = format!("https://claude.ai/code/session_{}", "a".repeat(65));
    for url in [
        "http://claude.ai/code/session_aaaa",
        "https://claude.ai/code/session_aaaa?x=1",
        long.as_str(),
        "file:///etc/hosts",
        "calc.exe",
    ] {
        let (answer, links) = open(url, &Arc::default());
        assert_eq!(refusal(answer), json!({ "code": "invalid" }), "{url}");
        assert!(links.is_empty(), "{url}");
    }
}

#[test]
fn pos_a_session_link_reaches_the_opener_once() {
    let url = "https://claude.ai/code/session_aaaa";
    let (answer, links) = open(url, &Arc::default());
    assert_eq!(answer, Ok(Value::Null));
    assert_eq!(links, [url]);
}

#[test]
fn neg_an_opener_that_fails_is_unavailable() {
    let opener = Arc::new(Recorded {
        refuses: true,
        ..Recorded::default()
    });
    let (answer, links) = open("https://claude.ai/code/session_aaaa", &opener);
    assert_eq!(refusal(answer), json!({ "code": "unavailable" }));
    assert_eq!(links.len(), 1);
}
