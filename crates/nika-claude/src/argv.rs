//! The argv that starts Claude Code.

use std::ffi::OsString;

use nika_kernel::ids::{Brief, ModelId, SessionId};
use serde_json::Value;

/// Claude's argv, without the program: `--model <m> --session-id <uuid> --settings <json> --
/// <brief>`.
///
/// The settings go inline as one compact JSON argument. The brief is the one element after `--`,
/// so a brief that starts with `-` is not read as a flag; it is never split, quoted or touched.
/// No permission mode is passed at all, so no bypass can be set.
#[must_use]
pub fn claude_args(
    model: &ModelId,
    session: &SessionId,
    settings: &Value,
    brief: &Brief,
) -> Vec<OsString> {
    vec![
        "--model".into(),
        model.as_str().into(),
        "--session-id".into(),
        session.as_str().into(),
        "--settings".into(),
        settings.to_string().into(),
        "--".into(),
        brief.as_str().into(),
    ]
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use nika_kernel::ids::{Brief, ModelId, SessionId};
    use serde_json::json;

    use super::claude_args;

    fn model() -> ModelId {
        ModelId::parse("claude-haiku-5-5").unwrap()
    }

    fn session() -> SessionId {
        SessionId::from_random([0x21; 16])
    }

    #[test]
    fn pos_claude_args_order_and_brief_is_one_element_after_double_dash() {
        let settings = json!({"hooks": {"Stop": []}});
        let brief = Brief::parse("say hello").unwrap();
        let args = claude_args(&model(), &session(), &settings, &brief);
        let expected: Vec<OsString> = [
            "--model",
            "claude-haiku-5-5",
            "--session-id",
            session().as_str(),
            "--settings",
            &settings.to_string(),
            "--",
            "say hello",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        assert_eq!(args, expected);
    }

    #[test]
    fn pos_brief_with_dash_quotes_newlines_and_unicode_is_not_split_or_quoted() {
        let text = "-x \"quoted\" 'single'\nsecond line é 日本語 --model $HOME `x` ; &";
        let brief = Brief::parse(text).unwrap();
        let args = claude_args(&model(), &session(), &json!({}), &brief);
        assert_eq!(args.len(), 8);
        assert_eq!(args[6], OsString::from("--"));
        assert_eq!(args[7], OsString::from(text));
    }

    #[test]
    fn pos_the_settings_are_one_inline_json_argument_that_reads_back() {
        let settings = json!({"hooks": {"Stop": [{"hooks": [{"type": "http", "url": "u v"}]}]}});
        let brief = Brief::parse("say hello").unwrap();
        let args = claude_args(&model(), &session(), &settings, &brief);
        let inline = args[5].to_str().unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(inline).unwrap(),
            settings
        );
        assert!(!inline.contains('\n'), "compact JSON on one line");
    }

    #[test]
    fn neg_nothing_but_the_brief_follows_the_double_dash() {
        let brief = Brief::parse("one two").unwrap();
        let args = claude_args(&model(), &session(), &json!({}), &brief);
        let at = args.iter().position(|arg| arg == "--").unwrap();
        assert_eq!(&args[at + 1..], [OsString::from("one two")]);
        // No permission mode or other flag of nika's own joins the argv in E1.
        for arg in &args[..at] {
            let text = arg.to_str().unwrap();
            assert!(
                !text.starts_with("--permission") && text != "--resume",
                "{text}"
            );
        }
    }
}
