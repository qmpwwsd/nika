//! The bytes under the `sig`: compact JSON, as `JSON.stringify` of 0.x writes it, for rows
//! without trailing spaces (1.0 hashes rows with trailing spaces cut).

use serde_json::Value;

use super::{Body, Focus, PlanOption, Question, Review, Step, Tab};
use crate::text::sig16;

/// The step with its `sig`.
pub(super) fn signed(mut step: Step) -> Step {
    step.sig = sig16(identity(&step).as_bytes());
    step
}

/// The step with the `view` of its preview, once it has its `sig`.
pub(super) fn viewed(mut step: Step) -> Step {
    let note = match &step.body {
        Body::Question(question) => question.preview.as_ref().and_then(|p| p.note.clone()),
        _ => None,
    };
    let view = view_sig(&step, note.as_deref());
    if let (Body::Question(question), Some(view)) = (&mut step.body, view)
        && let Some(preview) = &mut question.preview
    {
        preview.view = view;
    }
    step
}

/// 16 hex digits over `[sig,focus,rows,hidden,fallback,note]`: what an answer must not outrun.
/// `note` replaces the step's own, so the view of the step can be computed as it will stand
/// once its note is typed. `focus` is the option's number, `"chat"` or `null`. `None` for a
/// step without a preview.
#[must_use]
pub fn view_sig(step: &Step, note: Option<&str>) -> Option<String> {
    let Body::Question(question) = &step.body else {
        return None;
    };
    let preview = question.preview.as_ref()?;
    let focus = match step.focus {
        Some(Focus::Option(n)) => Value::from(n),
        Some(Focus::Chat) => text("chat"),
        Some(Focus::Button) | None => Value::Null,
    };
    let bytes = Value::Array(vec![
        text(&step.sig),
        focus,
        preview.rows.iter().map(|row| text(row)).collect(),
        Value::from(preview.hidden),
        Value::Bool(preview.fallback),
        note.map_or(Value::Null, text),
    ]);
    Some(sig16(bytes.to_string().as_bytes()))
}

/// `["ask",["question",[headers],current,question,multi,[[label,description]…]]]`, with a
/// preview marker on a step that has one; `["ask",["review",[headers],warn,[[question,answer]…]]]`;
/// `["plan",["plan",rows,[[label,textBool]…]]]`, for "Switch model?" with its paragraphs as rows
/// and its title last. It holds the content a key of one request must not change: not the focus,
/// the checks or the typed text.
pub(crate) fn identity(step: &Step) -> String {
    let (kind, id) = match &step.body {
        Body::Question(question) => ("ask", of_question(question)),
        Body::Review(review) => ("ask", of_review(review)),
        Body::Plan(plan) => ("plan", of_plan(&plan.rows, &plan.options, None)),
        Body::Switch(switch) => (
            "plan",
            of_plan(&switch.paragraphs, &switch.options, Some(&switch.title)),
        ),
    };
    pair(kind.into(), id).to_string()
}

fn pair(first: Value, second: Value) -> Value {
    Value::Array(vec![first, second])
}

fn text(t: &str) -> Value {
    Value::String(t.to_owned())
}

fn headers(tabs: &[Tab]) -> Value {
    tabs.iter().map(|tab| text(&tab.header)).collect()
}

fn of_review(review: &Review) -> Value {
    let pairs = review
        .pairs
        .iter()
        .map(|p| pair(text(&p.question), text(&p.answer)))
        .collect();
    Value::Array(vec![
        text("review"),
        headers(&review.tabs),
        Value::Bool(review.warn),
        Value::Array(pairs),
    ])
}

fn of_plan(rows: &[String], options: &[PlanOption], title: Option<&str>) -> Value {
    let rows = rows.iter().map(|row| text(row)).collect();
    let options = options
        .iter()
        .map(|option| pair(text(&option.label), Value::Bool(option.text)))
        .collect();
    let mut id = vec![text("plan"), Value::Array(rows), Value::Array(options)];
    id.extend(title.map(text));
    Value::Array(id)
}

fn of_question(question: &Question) -> Value {
    let headers = headers(&question.tabs);
    let options = question
        .options
        .iter()
        .map(|choice| {
            let description = choice.description.as_deref().map_or(Value::Null, text);
            pair(text(&choice.label), description)
        })
        .collect();
    let mut id = vec![
        text("question"),
        headers,
        Value::from(question.current),
        text(&question.question),
        Value::Bool(question.multi),
        Value::Array(options),
    ];
    if question.preview.is_some() {
        let mut marker = serde_json::Map::new();
        marker.insert("preview".to_owned(), Value::Bool(true));
        id.push(Value::Object(marker));
    }
    Value::Array(id)
}
