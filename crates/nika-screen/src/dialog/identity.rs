//! The bytes under the `sig`: compact JSON, as `JSON.stringify` of 0.x writes it.

use serde_json::Value;

use super::{Body, Question, Step};

/// `["ask",["question",[headers],current,question,multi,[[label,description]…]]]`, with a
/// preview marker on a step that has one. It holds the content a key of one request must not
/// change: not the focus, the checks or the typed text. `None` for a body nothing builds yet.
pub(crate) fn identity(step: &Step) -> Option<String> {
    match &step.body {
        Body::Question(question) => Some(pair("ask".into(), of_question(question)).to_string()),
        Body::Review(_) | Body::Plan(_) | Body::Switch(_) => None,
    }
}

fn pair(first: Value, second: Value) -> Value {
    Value::Array(vec![first, second])
}

fn of_question(question: &Question) -> Value {
    let text = |t: &str| Value::String(t.to_owned());
    let headers = question.tabs.iter().map(|tab| text(&tab.header)).collect();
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
        Value::Array(headers),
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
