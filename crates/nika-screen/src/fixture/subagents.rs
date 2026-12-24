//! `subagentRows` of `test/helpers.js`, as texts.

use crate::text::width;

/// Claude's hover pointer: on `main`, or on the agent row of this index.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pointer {
    Main,
    Agent(usize),
}

/// One agent row: type, label, elapsed time, tokens.
#[derive(Clone)]
pub(crate) struct Agent {
    pub label: String,
    pub elapsed: &'static str,
    pub tokens: Option<&'static str>,
}

pub(crate) fn agent(label: &str) -> Agent {
    Agent {
        label: label.to_owned(),
        elapsed: "5s",
        tokens: Some("\u{2193} 23.4k"),
    }
}

/// The rows Claude draws below the footer while subagents run.
pub(crate) struct Subagents {
    pub cols: usize,
    pub agents: Vec<Agent>,
    pub more: usize,
    pub blank: bool,
    pub main: bool,
    pub pointer: Option<Pointer>,
}

impl Subagents {
    pub(crate) fn of(n: usize) -> Self {
        Self {
            cols: 120,
            agents: (1..=n).map(|i| agent(&format!("Agent {i}"))).collect(),
            more: 0,
            blank: true,
            main: true,
            pointer: None,
        }
    }

    pub(crate) fn rows(&self) -> Vec<String> {
        let lead = |which| {
            if self.pointer == Some(which) {
                "\u{276f} "
            } else {
                "  "
            }
        };
        let mut rows = Vec::new();
        if self.blank {
            rows.push(String::new());
        }
        if self.main {
            rows.push(format!("{}\u{23fa} main", lead(Pointer::Main)));
        }
        for (i, a) in self.agents.iter().enumerate() {
            let head = format!("{}\u{25ef} Explore  {}", lead(Pointer::Agent(i)), a.label);
            let tail = match a.tokens {
                Some(tokens) => format!("{} \u{b7} {tokens} tokens", a.elapsed),
                None => a.elapsed.to_owned(),
            };
            let gap = self.cols.saturating_sub(width(&head) + width(&tail)).max(1);
            rows.push(format!("{head}{}{tail}", " ".repeat(gap)));
        }
        if self.more > 0 {
            rows.push(format!("  \u{2193} {} more", self.more));
        }
        rows
    }
}

/// `n` agents under the footer.
pub(crate) fn agents(n: usize) -> Vec<String> {
    Subagents::of(n).rows()
}
