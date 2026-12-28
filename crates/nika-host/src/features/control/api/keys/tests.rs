//! The arguments of `session.keys`: what is taken, and what is refused before anything counts.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::ids::AgentId;
use serde_json::{Value, json};

use super::*;
use crate::features::control::app::Activity;
use crate::features::sessions::{Rig, Sessions};
use crate::shared::clock::Clock;
use crate::shared::events::EventBus;

const AGENT: &str = "3333333333333333";

fn with(mut args: Value) -> Value {
    args["agent"] = json!(AGENT);
    args
}

fn service(rig: &Rig) -> ControlService {
    let sessions = Arc::new(Sessions::new());
    let clock: Arc<dyn Clock> = rig.clock.clone();
    let id = AgentId::parse(AGENT).unwrap();
    sessions.add_terminal(id, Arc::clone(&rig.terminal), Arc::clone(&clock));
    ControlService::new(sessions, Activity::new(EventBus::new(), clock))
}

/// The check and the handler of the op.
fn call(service: &ControlService, args: &Value) -> Result<Value, ErrorBody> {
    check(args)?;
    let (id, ask) = keys_args(args)?;
    service.keys(&id, ask)
}

fn invalid_args() -> Vec<Value> {
    let long = "x".repeat(1025);
    let wide = "\u{1f600}".repeat(1025);
    let mut bad = vec![
        json!({}),
        json!({"text": "a", "paste": "b"}),
        json!({"text": "a", "paste": "\u{1}"}),
        json!({"keys": vec!["Enter"; 9]}),
        json!({"keys": ["Enter", "C-d"]}),
        json!({"text": ""}),
        json!({"keys": []}),
        json!({"text": "", "paste": "", "keys": []}),
        json!({"paste": "\u{1}\u{2}"}),
        json!({"paste": "\u{1b}\u{1}"}),
        json!({"text": long}),
        json!({"text": long, "keys": ["Enter"]}),
        json!({"text": wide}),
        json!({"text": 5}),
        json!({"text": {}}),
        json!({"paste": 5}),
        json!({"paste": ["a"]}),
        json!({"paste": "x".repeat(16385)}),
        // Dropped without the limit's own check, the paste would leave Enter alone.
        json!({"paste": "x".repeat(16385), "keys": ["Enter"]}),
        json!({"paste": "\u{65e5}".repeat(5462)}),
        json!({"keys": "Enter"}),
        json!({"keys": {}}),
        json!({"keys": [5]}),
        json!({"keys": [null]}),
        json!({"keys": [["Enter"]]}),
        json!({"text": "a", "send": true}),
        json!({"text": "a", "pane": "1"}),
    ];
    for name in [
        "enter",
        "Enter ",
        "-l",
        "F1",
        "__proto__",
        "C-d",
        "C-Home ",
        " C-End",
        "C-Home\n",
        "c-home",
        "C-end",
        "C-PPage",
        "M-Home",
        "S-Home",
        "C-Home;C-End",
        "C-Home C-End",
    ] {
        bad.push(json!({"keys": [name]}));
    }
    // Every C0, DEL and C1 stands for its class.
    for c in "\0\u{3}\u{7}\u{8}\t\n\r\u{1b}\u{1f}\u{7f}\u{80}\u{9b}\u{9f}".chars() {
        bad.push(json!({"text": format!("ab{c}cd")}));
    }
    bad
}

#[test]
fn neg_wrong_arguments_are_invalid_and_count_nothing() {
    let rig = Rig::idle();
    let service = service(&rig);
    for args in invalid_args() {
        let error = call(&service, &with(args.clone())).expect_err("refused");
        assert_eq!(error.code, ErrorCode::Invalid, "{args}");
    }
    for args in [
        json!("x"),
        json!(null),
        json!({"text": "a"}),
        json!({"agent": "no", "text": "a"}),
    ] {
        let error = call(&service, &args).expect_err("refused");
        assert_eq!(error.code, ErrorCode::Invalid, "{args}");
    }

    for _ in 0..20 {
        let answer = call(&service, &with(json!({"keys": ["Up"]})));
        assert_eq!(answer, Ok(json!({"sent": 1})));
    }
    // 20 keys of 3 bytes each: the terminal may join writes that wait.
    assert_eq!(rig.log().concat().len(), 60);
}

#[test]
fn pos_the_most_that_is_allowed_is_taken_and_null_or_empty_counts_as_absent() {
    for (args, parts) in [
        (
            json!({"keys": vec!["Down"; 8], "text": null, "paste": null}),
            8,
        ),
        (json!({"text": "x".repeat(1024)}), 2),
        (json!({"text": "", "keys": ["Enter"]}), 1),
        (json!({"paste": "\u{1b}\u{1}", "keys": ["Enter"]}), 1),
        (json!({"paste": "\u{65e5}".repeat(5461)}), 1),
        (json!({"keys": ["C-Home", "C-End"]}), 2),
        (json!({"text": "a", "paste": ""}), 1),
    ] {
        let rig = Rig::idle();

        let answer = call(&service(&rig), &with(args.clone()));

        assert_eq!(answer, Ok(json!({"sent": parts})), "{args}");
    }
}

#[test]
fn neg_wrong_input_arguments_are_invalid() {
    let most = "x".repeat(16 * 1024 + 12);
    for args in [
        json!({}),
        json!({"agent": AGENT}),
        json!({"data": "a"}),
        json!({"agent": "no", "data": "a"}),
        json!({"agent": AGENT, "data": ""}),
        json!({"agent": AGENT, "data": null}),
        json!({"agent": AGENT, "data": 5}),
        json!({"agent": AGENT, "data": ["a"]}),
        json!({"agent": AGENT, "data": format!("{most}x")}),
        json!({"agent": AGENT, "data": "\u{65e5}".repeat(5466)}),
        json!({"agent": AGENT, "data": "a", "keys": []}),
        json!("x"),
    ] {
        let error = input_args(&args).map(|_| ()).expect_err("refused");
        assert_eq!(error.code, ErrorCode::Invalid);
        assert_eq!(check_input(&args), Err(error));
    }

    for data in ["a", most.as_str()] {
        let args = json!({"agent": AGENT, "data": data});
        assert_eq!(
            input_args(&args).map(|(_, data)| data.len()),
            Ok(data.len())
        );
    }
}

/// CRLF and CR become LF, and every other control but tab goes, so no paste ends itself.
#[test]
fn neg_a_paste_cannot_forge_its_end_mark() {
    let rig = Rig::idle();
    let evil = "a\u{1b}[201~b\u{1b}[200~c\u{0}d\u{3}e\u{7}f\u{8}g\u{b}h\u{c}i\u{7f}j\
                \u{80}k\u{9b}l\u{9f}m\tn\r\no\rp";

    let answer = call(&service(&rig), &with(json!({"paste": evil})));

    assert_eq!(answer, Ok(json!({"sent": 1})));
    let pasted = "\u{1b}[200~a[201~b[200~cdefghijklm\tn\no\np\u{1b}[201~";
    assert_eq!(rig.log(), [pasted.as_bytes().to_vec()]);
}
