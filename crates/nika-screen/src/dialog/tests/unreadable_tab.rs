//! Port map row G8: the Submit mark on the wrong step.

use super::fixtures::{Ask, Mark, SUBMIT, ask};
use super::review_fixture::Review;
use super::unreadable::assert_reason;
use crate::dialog::Reason;

#[test]
fn neg_the_submit_mark_on_the_wrong_step_is_tab() {
    assert_reason(
        Ask {
            current: vec![SUBMIT],
            ..ask()
        }
        .rows(),
        Reason::Tab,
    );
    assert_reason(
        Review {
            current: 0,
            ..Review::default()
        }
        .rows(),
        Reason::Tab,
    );
    let unmarked = Review {
        mark: Mark::None,
        ..Review::default()
    };
    assert_reason(unmarked.rows(), Reason::Tab);
}
