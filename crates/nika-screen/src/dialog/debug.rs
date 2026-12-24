//! `Debug` of the dialog's types that hold screen text: lengths and counts, never the text.

use std::fmt;

use super::{Choice, Pair, Plan, PlanOption, Question, Switch, Tab};

/// The length of a text, printed in its place.
fn chars(text: &str) -> usize {
    text.chars().count()
}

impl fmt::Debug for Pair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pair")
            .field("question_chars", &chars(&self.question))
            .field("answer_chars", &chars(&self.answer))
            .finish()
    }
}

impl fmt::Debug for PlanOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlanOption")
            .field("n", &self.n)
            .field("label_chars", &chars(&self.label))
            .field("text", &self.text)
            .finish()
    }
}

impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plan")
            .field("options", &self.options)
            .field("text_row", &self.text_row)
            .field("rows", &self.rows.len())
            .finish()
    }
}

impl fmt::Debug for Switch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Switch")
            .field("title_chars", &chars(&self.title))
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Tab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tab")
            .field("header_chars", &chars(&self.header))
            .field("answered", &self.answered)
            .finish()
    }
}

impl fmt::Debug for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Choice")
            .field("n", &self.n)
            .field("label_chars", &chars(&self.label))
            .field("described", &self.description.is_some())
            .field("checked", &self.checked)
            .finish()
    }
}

impl fmt::Debug for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Question")
            .field("tabs", &self.tabs)
            .field("current", &self.current)
            .field("question_chars", &chars(&self.question))
            .field("multi", &self.multi)
            .field("options", &self.options)
            .field("text_row", &self.text_row)
            .field("chat", &self.chat)
            .field("button", &self.button)
            .field("preview", &self.preview)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Choice, Pair, Plan, PlanOption, Question, Switch, Tab};

    const SECRET: &str = "s3cret";

    fn secret() -> String {
        SECRET.to_owned()
    }

    /// The debug text, which must not hold the secret.
    fn printed(value: &dyn std::fmt::Debug) -> String {
        let out = format!("{value:?}");
        assert!(!out.contains(SECRET), "{out}");
        out
    }

    fn option() -> PlanOption {
        PlanOption {
            n: 2,
            label: secret(),
            text: false,
        }
    }

    #[test]
    fn neg_debug_of_a_pair_prints_no_text() {
        let pair = Pair {
            question: secret(),
            answer: secret(),
        };
        assert!(printed(&pair).contains("answer_chars: 6"));
    }

    #[test]
    fn neg_debug_of_a_plan_option_prints_no_text() {
        assert!(printed(&option()).contains("n: 2"));
    }

    #[test]
    fn neg_debug_of_a_plan_prints_no_text() {
        let plan = Plan {
            options: vec![option()],
            text_row: None,
            rows: vec![secret(), secret()],
        };
        assert!(printed(&plan).contains("rows: 2"));
    }

    #[test]
    fn neg_debug_of_a_switch_prints_no_text() {
        let switch = Switch {
            title: secret(),
            paragraphs: [secret(), secret()],
            options: vec![option()],
        };
        assert!(printed(&switch).contains("title_chars: 6"));
    }

    #[test]
    fn neg_debug_of_a_tab_prints_no_text() {
        let tab = Tab {
            header: secret(),
            answered: true,
        };
        assert!(printed(&tab).contains("answered: true"));
    }

    #[test]
    fn neg_debug_of_a_choice_prints_no_text() {
        let choice = Choice {
            n: 1,
            label: secret(),
            description: Some(secret()),
            checked: true,
        };
        assert!(printed(&choice).contains("described: true"));
    }

    #[test]
    fn neg_debug_of_a_question_prints_no_text() {
        let question = Question {
            tabs: Vec::new(),
            current: 0,
            question: secret(),
            multi: false,
            options: Vec::new(),
            text_row: None,
            chat: None,
            button: None,
            preview: None,
        };
        assert!(printed(&question).contains("question_chars: 6"));
    }
}
