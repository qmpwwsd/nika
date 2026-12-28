//! A Stop that comes while another op types: the typing it interrupts ends there.

use super::*;
use crate::features::control::app::keys::KeysAsk;

/// A text of two chunks; the second is 324 `b`.
fn long() -> String {
    format!("{}{}", "a".repeat(700), "b".repeat(324))
}

/// Runs `op` on a busy agent and stops the agent in the pause after the first chunk. The op is
/// refused with `not-idle`, says that one write went out, and types no second chunk.
///
/// The pause is 300 ms of real time. On a machine so loaded that the Stop comes after it, the
/// second chunk stands before the Escape; that run shows nothing and is made again.
fn stopped_in_the_pause(
    op: impl Fn(&Agent) -> Box<dyn FnOnce() -> Result<Value, ErrorBody> + Send>,
) {
    for _ in 0..5 {
        let agent = Agent::with(busy());
        let (done, answer) = mpsc::channel();
        let run = op(&agent);
        thread::spawn(move || done.send(run()));
        let since = Instant::now();
        while agent.rig.log().is_empty() {
            assert!(since.elapsed() < WAIT, "no first chunk");
            thread::sleep(Duration::from_millis(1));
        }

        assert_eq!(stop(&agent), stopped(1));
        let late = log(&agent).ends_with(b"b\x1b");
        agent.rig.advance(40);
        let answer = answer.recv_timeout(WAIT).unwrap();
        if late {
            continue;
        }

        assert_eq!(refusal(answer), ("not-idle".to_owned(), json!(1)));
        let wanted = [&b"a".repeat(700)[..], ESC].concat();
        assert_eq!(log(&agent), wanted);
        return;
    }
    panic!("the Stop never came in the pause");
}

#[test]
fn neg_a_stop_in_the_pause_of_a_long_text_ends_the_text() {
    stopped_in_the_pause(|agent| {
        let (service, id) = (agent.service.clone(), agent.id.clone());
        let ask = KeysAsk {
            text: Some(long()),
            ..KeysAsk::default()
        };
        Box::new(move || service.keys(&id, ask))
    });
}

#[test]
fn neg_a_stop_in_the_pause_of_live_typing_ends_the_typing() {
    stopped_in_the_pause(|agent| {
        let (service, id) = (agent.service.clone(), agent.id.clone());
        Box::new(move || service.input(&id, &long()))
    });
}
