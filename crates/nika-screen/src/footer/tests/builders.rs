//! `subagentRows`, `taskRows` and `taskScreen` of `test/helpers.js`, as texts.

use crate::text::width;

/// Claude's hover pointer: on `main`, or on the agent row of this index.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pointer {
    Main,
    Agent(usize),
}

/// One agent row: type, label, elapsed time, tokens.
#[derive(Clone)]
pub(super) struct Agent {
    pub label: String,
    pub elapsed: &'static str,
    pub tokens: Option<&'static str>,
}

pub(super) fn agent(label: &str) -> Agent {
    Agent {
        label: label.to_owned(),
        elapsed: "5s",
        tokens: Some("\u{2193} 23.4k"),
    }
}

/// The rows Claude draws below the footer while subagents run.
pub(super) struct Subagents {
    pub cols: usize,
    pub agents: Vec<Agent>,
    pub more: usize,
    pub blank: bool,
    pub main: bool,
    pub pointer: Option<Pointer>,
}

impl Subagents {
    pub(super) fn of(n: usize) -> Self {
        Self {
            cols: 120,
            agents: (1..=n).map(|i| agent(&format!("Agent {i}"))).collect(),
            more: 0,
            blank: true,
            main: true,
            pointer: None,
        }
    }

    pub(super) fn rows(&self) -> Vec<String> {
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
pub(super) fn agents(n: usize) -> Vec<String> {
    Subagents::of(n).rows()
}

const LABELS: [&str; 7] = [
    "Draft the outline",
    "Check the sample data",
    "Write the summary",
    "Review the notes",
    "Tidy the folders",
    "Plan the next step",
    "Collect the figures",
];

/// The rule row above the task block.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Rule {
    Labelled,
    Plain,
    Indented,
    None,
}

/// Overrides of the header numbers.
#[derive(Clone, Copy, Default)]
pub(super) struct Claim {
    pub total: Option<usize>,
    pub done: Option<usize>,
    pub doing: Option<usize>,
    pub open: Option<usize>,
}

/// The rows Claude draws below a dialog while it keeps a task list (the 2.1.325 form).
#[derive(Clone)]
pub(super) struct Tasks {
    pub cols: usize,
    pub rule: Rule,
    pub blank: Option<usize>,
    pub gap: usize,
    pub doing: usize,
    pub open: usize,
    pub shown_done: usize,
    pub hidden_doing: usize,
    pub hidden_open: usize,
    pub hidden_done: usize,
    pub order: Option<&'static str>,
    pub hidden_text: Option<&'static str>,
    pub claim: Claim,
    pub head: Option<String>,
    pub labels: Vec<&'static str>,
}

impl Default for Tasks {
    fn default() -> Self {
        Self {
            cols: 120,
            rule: Rule::Labelled,
            blank: None,
            gap: 1,
            doing: 1,
            open: 1,
            shown_done: 2,
            hidden_doing: 0,
            hidden_open: 0,
            hidden_done: 3,
            order: None,
            hidden_text: None,
            claim: Claim::default(),
            head: None,
            labels: LABELS.to_vec(),
        }
    }
}

impl Tasks {
    /// The session with a name (a labelled rule) or without one (no rule).
    pub(super) fn named(named: bool) -> Self {
        Self {
            rule: if named { Rule::Labelled } else { Rule::None },
            ..Self::default()
        }
    }

    /// A block with no task at all, to which the caller adds numbers.
    pub(super) fn bare() -> Self {
        Self {
            doing: 0,
            open: 0,
            shown_done: 0,
            hidden_done: 0,
            ..Self::default()
        }
    }

    fn kinds(&self) -> Vec<char> {
        match self.order {
            Some(order) => order.chars().collect(),
            None => [('d', self.doing), ('x', self.shown_done), ('o', self.open)]
                .into_iter()
                .flat_map(|(kind, n)| std::iter::repeat_n(kind, n))
                .collect(),
        }
    }

    fn header(&self) -> String {
        if let Some(head) = &self.head {
            return head.clone();
        }
        let kinds = self.kinds();
        let count = |kind| kinds.iter().filter(|k| **k == kind).count();
        let done = count('x') + self.hidden_done;
        let doing = count('d') + self.hidden_doing;
        let open = count('o') + self.hidden_open;
        let total = self.claim.total.unwrap_or(done + doing + open);
        let done = self.claim.done.unwrap_or(done);
        let doing = self.claim.doing.unwrap_or(doing);
        let open = self.claim.open.unwrap_or(open);
        let doing = if doing > 0 {
            format!("{doing} in progress, ")
        } else {
            String::new()
        };
        format!("  {total} tasks ({done} done, {doing}{open} open)")
    }

    fn overflow(&self) -> Option<String> {
        if let Some(text) = self.hidden_text {
            return Some(text.to_owned());
        }
        let parts: Vec<String> = [
            (self.hidden_doing, "in progress"),
            (self.hidden_open, "pending"),
            (self.hidden_done, "completed"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, word)| format!("{n} {word}"))
        .collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    fn rule_row(&self) -> Option<String> {
        let dashes = |n| "\u{2500}".repeat(n);
        let label = "demo-session";
        match self.rule {
            Rule::None => None,
            Rule::Plain => Some(dashes(self.cols)),
            Rule::Indented => Some(format!("  {}", dashes(self.cols - 2))),
            Rule::Labelled => Some(format!(
                "{} {label} \u{2500}",
                dashes(self.cols.saturating_sub(label.len() + 3).max(2))
            )),
        }
    }

    pub(super) fn rows(&self) -> Vec<String> {
        let blank = self.blank.unwrap_or(usize::from(self.rule == Rule::None));
        let mut rows = vec![String::new(); blank];
        if let Some(rule) = self.rule_row() {
            rows.push(rule);
            rows.extend(vec![String::new(); self.gap]);
        }
        rows.push(self.header());
        for (kind, label) in self.kinds().iter().zip(self.labels.iter().cycle()) {
            let glyph = match kind {
                'd' => '\u{25fc}',
                'x' => '\u{2714}',
                _ => '\u{25fb}',
            };
            rows.push(format!("  {glyph} {label}"));
        }
        if let Some(overflow) = self.overflow() {
            rows.push(format!("   \u{2026} +{overflow}"));
        }
        rows
    }
}

/// A whole screen of `rows` rows with the block at the bottom.
pub(super) fn task_screen(dialog: &[String], rows: usize, named: bool) -> Vec<String> {
    const TOP: usize = 12;
    let mut screen: Vec<String> = (0..TOP)
        .map(|i| {
            if i % 3 == 2 {
                String::new()
            } else {
                format!("\u{23fa} older text {i}")
            }
        })
        .collect();
    let base = Tasks::named(named).rows();
    let lead = base.iter().position(|row| !row.is_empty()).unwrap_or(0);
    let blanks = rows.saturating_sub(TOP + dialog.len() + base.len());
    screen.extend_from_slice(dialog);
    let tail = Tasks {
        blank: Some(lead + blanks),
        ..Tasks::named(named)
    };
    screen.extend(tail.rows());
    screen
}
