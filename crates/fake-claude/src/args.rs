//! claude's argv as nika builds it: `--model <m> --session-id <uuid> --settings <json> -- <brief>`.

use std::ffi::OsString;

use serde_json::Value;

/// What the argv holds that the scenarios use.
#[derive(Debug)]
pub(crate) struct Args {
    /// The session id, a UUID.
    pub(crate) session_id: String,
    /// The `--settings` JSON, an object.
    pub(crate) settings: Value,
    /// The one element after `--`.
    pub(crate) brief: String,
}

/// Reads the argv (without the program name).
///
/// A usage error is the text that the program prints before it exits 2. Every flag is needed once;
/// any other flag, a flag without its value, a second brief or a brief that is not UTF-8 is an
/// error.
pub(crate) fn parse(argv: &[OsString]) -> Result<Args, &'static str> {
    let (mut model, mut session_id, mut settings) = (None, None, None);
    let mut rest = argv.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str().ok_or("an argument before `--` is not UTF-8")? {
            "--model" => take(&mut model, rest.next())?,
            "--session-id" => take(&mut session_id, rest.next())?,
            "--settings" => take(&mut settings, rest.next())?,
            "--" => return finish([model, session_id, settings], rest.as_slice()),
            _ => return Err("unknown argument"),
        }
    }
    Err("no `--` and brief")
}

/// Keeps the value of a flag that has not been given yet.
fn take(slot: &mut Option<String>, value: Option<&OsString>) -> Result<(), &'static str> {
    if slot.is_some() {
        return Err("a flag is given twice");
    }
    let value = value.ok_or("a flag has no value")?;
    *slot = Some(value.to_str().ok_or("a value is not UTF-8")?.to_owned());
    Ok(())
}

/// Checks the three flags and the elements after `--`, which must be one brief.
fn finish(flags: [Option<String>; 3], after: &[OsString]) -> Result<Args, &'static str> {
    let [model, session_id, settings] = flags;
    model.ok_or("--model is missing")?;
    let session_id = session_id.ok_or("--session-id is missing")?;
    let settings = settings.ok_or("--settings is missing")?;
    let [brief] = after else {
        return Err("`--` must be followed by exactly one brief");
    };
    let brief = brief.to_str().ok_or("the brief is not UTF-8")?.to_owned();
    if !is_uuid(&session_id) {
        return Err("--session-id is not a UUID");
    }
    let settings: Value = serde_json::from_str(&settings).map_err(|_| "--settings is not JSON")?;
    if !settings.is_object() {
        return Err("--settings is not a JSON object");
    }
    Ok(Args {
        session_id,
        settings,
        brief,
    })
}

/// `8-4-4-4-12` hex digits.
fn is_uuid(text: &str) -> bool {
    let dash = |at: usize| matches!(at, 8 | 13 | 18 | 23);
    text.len() == 36
        && text.bytes().enumerate().all(|(at, b)| {
            if dash(at) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::parse;
    use crate::testing::{SESSION, argv, full};

    #[test]
    fn pos_the_argv_of_nika_is_read() {
        let args = parse(&full("{\"hooks\":{}}", "say hello")).unwrap();
        assert_eq!(args.session_id, SESSION);
        assert_eq!(args.settings, serde_json::json!({"hooks": {}}));
        assert_eq!(args.brief, "say hello");
    }

    #[test]
    fn pos_flags_may_come_in_any_order() {
        let words = [
            "--settings",
            "{}",
            "--session-id",
            SESSION,
            "--model",
            "m",
            "--",
            "hi there",
        ];
        assert_eq!(parse(&argv(&words)).unwrap().brief, "hi there");
    }

    #[test]
    fn pos_a_brief_with_dash_quotes_newline_and_unicode_is_one_element() {
        let brief = "-x \"quoted\" 'single'\nsecond line é 日本語 --model";
        assert_eq!(parse(&full("{}", brief)).unwrap().brief, brief);
    }

    #[test]
    fn neg_unknown_flag_is_a_usage_error() {
        for flag in ["--permission-mode", "--resume", "-p", "--model=x", "stray"] {
            let mut words = full("{}", "say hello");
            words.insert(0, OsString::from(flag));
            assert!(parse(&words).is_err(), "{flag}");
        }
    }

    #[test]
    fn neg_missing_repeated_or_valueless_flags_are_usage_errors() {
        let words = ["--model", "m", "--session-id", SESSION, "--settings", "{}"];
        // `--` and the brief are missing.
        assert!(parse(&argv(&words)).is_err());
        // One flag of the three is missing, in turn.
        for skip in 0..3 {
            let mut kept: Vec<&str> = Vec::new();
            for (n, pair) in words.chunks(2).enumerate() {
                if n != skip {
                    kept.extend(pair);
                }
            }
            kept.extend(["--", "say hello"]);
            assert!(parse(&argv(&kept)).is_err(), "without flag {skip}");
        }
        // A flag twice, and a flag that ends the argv.
        let twice: Vec<_> = argv(&["--model", "m"])
            .into_iter()
            .chain(full("{}", "x"))
            .collect();
        assert_eq!(parse(&twice).unwrap_err(), "a flag is given twice");
        assert_eq!(
            parse(&argv(&["--model"])).unwrap_err(),
            "a flag has no value"
        );
    }

    #[test]
    fn neg_the_brief_is_exactly_one_element_after_double_dash() {
        let mut none = full("{}", "x");
        none.pop();
        assert!(parse(&none).is_err());
        let mut two = full("{}", "x");
        two.push(OsString::from("second"));
        assert!(parse(&two).is_err());
        // Without `--` a brief would be a positional argument of claude.
        let mut bare = full("{}", "x");
        bare.remove(6);
        assert!(parse(&bare).is_err());
    }

    #[test]
    fn neg_bad_session_id_or_settings_is_a_usage_error() {
        for id in [
            "",
            "not-a-uuid",
            "11111111-1111-4111-8111-11111111111",
            "g1111111-1111-4111-8111-111111111111",
        ] {
            let mut words = full("{}", "x");
            words[3] = OsString::from(id);
            assert!(parse(&words).is_err(), "{id}");
        }
        for settings in ["", "not json", "[]", "\"text\"", "null"] {
            assert!(parse(&full(settings, "x")).is_err(), "{settings}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn neg_a_brief_that_is_not_utf8_is_a_usage_error() {
        use std::os::unix::ffi::OsStringExt;
        let mut words = full("{}", "x");
        words[7] = OsString::from_vec(vec![0x66, 0xff, 0x6f]);
        assert!(parse(&words).is_err());
    }
}
