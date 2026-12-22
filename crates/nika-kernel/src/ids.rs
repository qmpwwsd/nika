//! The ids and secrets of the wire, each checked once where it enters.
//!
//! Each type holds a string that passed its check. [`parse`](AgentName::parse) and the makers
//! (`from_bytes`, `from_random`, `from_digest`) are the only ways in, and deserializing runs `parse`, so a value
//! of one of these types is valid wherever it travels. The checks are byte checks written by hand
//! and match the 0.x rules of `src/ids.js` and `src/spawn.js`. A refusal names the id and the
//! rule, never the refused text, so a bad token cannot reach a log through its error.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The most bytes a [`Brief`] may hold.
pub const BRIEF_MAX_BYTES: usize = 65_536;

/// An id or text that did not pass its check.
///
/// The message is `<what> <why>`, for example `agent name must be 1 to 40 characters …`. It never
/// holds the refused text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdError {
    what: &'static str,
    why: &'static str,
}

impl IdError {
    const fn new(what: &'static str, why: &'static str) -> Self {
        Self { what, why }
    }
}

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.what, self.why)
    }
}

impl std::error::Error for IdError {}

/// `b` is `0-9` or `a-z`.
const fn is_lower_alnum(b: u8) -> bool {
    b.is_ascii_digit() || b.is_ascii_lowercase()
}

/// `b` is `0-9` or `a-f`.
const fn is_lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || matches!(b, b'a'..=b'f')
}

/// `text` is exactly `len` characters of `0-9` and `a-f`.
fn is_lower_hex_of(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(is_lower_hex)
}

/// 1 to 40 characters of `a-z`, `0-9` and `-`, the first not `-` (`AGENT_NAME` of 0.x).
fn is_agent_name(text: &str) -> bool {
    is_lower_name(text, 40)
}

/// 1 to `max` characters of `a-z`, `0-9` and `-`, the first not `-`.
fn is_lower_name(text: &str, max: usize) -> bool {
    let bytes = text.as_bytes();
    (1..=max).contains(&bytes.len())
        && bytes.first().is_some_and(|b| is_lower_alnum(*b))
        && bytes.iter().all(|b| is_lower_alnum(*b) || *b == b'-')
}

/// 16 characters of `a-z` and `0-9` (`PROJECT_KEY` of 0.x).
fn is_project_key(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(is_lower_alnum)
}

/// A full model id or a Claude Code alias, either with the 1M-context suffix (`MODEL_ID` of 0.x).
fn is_model_id(text: &str) -> bool {
    let body = text.strip_suffix("[1m]").unwrap_or(text);
    match body.strip_prefix("claude-") {
        Some(rest) => {
            (3..=60).contains(&rest.len()) && rest.bytes().all(|b| is_lower_alnum(b) || b == b'-')
        }
        None => matches!(
            body,
            "opus" | "sonnet" | "haiku" | "fable" | "best" | "opusplan"
        ),
    }
}

/// A lowercase UUID of any version (`UUID` of 0.x): 8-4-4-4-12 hex digits.
fn is_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(at, b)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                *b == b'-'
            } else {
                is_lower_hex(*b)
            }
        })
}

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Adds `byte` to `out` as two lowercase hex digits.
fn push_hex(out: &mut String, byte: u8) {
    out.push(char::from(HEX_DIGITS[usize::from(byte >> 4)]));
    out.push(char::from(HEX_DIGITS[usize::from(byte & 0x0f)]));
}

/// `bytes` as lowercase hex.
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        push_hex(&mut out, *byte);
    }
    out
}

/// `a` equals `b`, comparing every byte when the lengths match, with no early exit on a
/// difference. The length is not secret: tokens have a fixed length.
fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0_u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// Serializes the type as its string and validates on deserialize through `parse`.
macro_rules! string_serde {
    ($name:ident) => {
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                Self::parse(&text).map_err(serde::de::Error::custom)
            }
        }
    };
}

/// A plain id: a string that `$check` accepts. Refusals read `$what $rule`.
macro_rules! text_id {
    ($(#[$meta:meta])* $name:ident, $what:literal, $rule:literal, $check:path) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            /// Checks `text` and keeps it.
            ///
            /// # Errors
            ///
            /// Returns an [`IdError`] when `text` does not match the rule of the type.
            pub fn parse(text: &str) -> Result<Self, IdError> {
                if $check(text) {
                    Ok(Self(text.to_owned()))
                } else {
                    Err(IdError::new($what, $rule))
                }
            }

            /// The checked text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        string_serde!($name);
    };
}

/// A secret of 32 random bytes written as 64 lowercase hex digits: redacted `Debug`, no
/// `Display`, compared only with `ct_eq`.
macro_rules! token {
    ($(#[$meta:meta])* $name:ident, $what:literal) => {
        $(#[$meta])*
        #[derive(Clone)]
        pub struct $name(String);

        impl $name {
            /// Checks `text` (64 lowercase hex digits) and keeps it.
            ///
            /// # Errors
            ///
            /// Returns an [`IdError`] when `text` is not 64 lowercase hex digits.
            pub fn parse(text: &str) -> Result<Self, IdError> {
                if is_lower_hex_of(text, 64) {
                    Ok(Self(text.to_owned()))
                } else {
                    Err(IdError::new($what, "must be 64 lowercase hex digits"))
                }
            }

            /// Writes `bytes`, drawn from the OS random source by the caller, as hex.
            #[must_use]
            pub fn from_bytes(bytes: [u8; 32]) -> Self {
                Self(hex(&bytes))
            }

            /// The secret as hex. It goes to the wire or the child's environment, never a log.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Whether `other` is this token, compared in constant time.
            #[must_use]
            pub fn ct_eq(&self, other: &str) -> bool {
                ct_eq_bytes(self.0.as_bytes(), other.as_bytes())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(…)"))
            }
        }

        string_serde!($name);
    };
}

// Declared after the macros, which they use.
mod choices;
mod names;

pub use choices::{BUILTIN_KINDS, KindIcon, ModelRole, PermissionMode, PluginState, SkillState};
pub use names::{
    CommandName, ImageRef, KindName, PluginName, RcName, RcPrefix, RunId, Sig, SkillName,
    SubagentId, TemplateName, ToolUseId,
};

text_id! {
    /// The name of a spawned agent: 1 to 40 characters of `a-z`, `0-9` and `-`, the first not `-`.
    AgentName, "agent name",
    "must be 1 to 40 characters of a-z, 0-9 and -, and start with a letter or digit",
    is_agent_name
}

text_id! {
    /// The key of a project: 16 characters of `a-z` and `0-9` (the first 16 hex digits of the
    /// sha256 of its real path, in 0.x).
    ProjectKey, "project key", "must be 16 characters of a-z and 0-9", is_project_key
}

text_id! {
    /// A model: a full id such as `claude-haiku-5-5` or one of `opus`, `sonnet`, `haiku`, `fable`,
    /// `best` and `opusplan`, either with the `[1m]` suffix. It is only ever one argv element.
    ModelId, "model id", "must be a Claude model id or alias", is_model_id
}

text_id! {
    /// The id the host gives an agent: 16 lowercase hex digits. A request names an agent by this
    /// id, never by an OS handle.
    AgentId, "agent id", "must be 16 lowercase hex digits", is_hex16
}

text_id! {
    /// The id of a Claude session: a lowercase UUID.
    SessionId, "session id", "must be a lowercase UUID", is_uuid
}

/// 16 lowercase hex digits.
fn is_hex16(text: &str) -> bool {
    is_lower_hex_of(text, 16)
}

impl ModelId {
    /// The model `role` has unless the user chose another.
    #[must_use]
    pub fn default_for(role: ModelRole) -> Self {
        let id = match role {
            ModelRole::Orchestrator => "claude-fable-5-1",
            ModelRole::Reasoner => "claude-opus-5-6",
            ModelRole::Builder => "claude-sonnet-5-6",
            ModelRole::Scout => "claude-haiku-5-5",
        };
        Self(id.to_owned())
    }
}

impl ProjectKey {
    /// Writes `first`, the first 8 bytes of the digest of a project's path, as 16 hex digits.
    #[must_use]
    pub fn from_digest(first: [u8; 8]) -> Self {
        Self(hex(&first))
    }
}

impl AgentId {
    /// Writes `bytes`, drawn from the OS random source by the caller, as 16 hex digits.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 8]) -> Self {
        Self(hex(&bytes))
    }
}

impl SessionId {
    /// Makes a version 4 UUID from `bytes`, drawn from the OS random source by the caller: the
    /// version and variant bits are set, the other 122 bits stay as given.
    #[must_use]
    pub fn from_random(mut bytes: [u8; 16]) -> Self {
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let mut text = String::with_capacity(36);
        for (at, byte) in bytes.iter().enumerate() {
            if matches!(at, 4 | 6 | 8 | 10) {
                text.push('-');
            }
            push_hex(&mut text, *byte);
        }
        Self(text)
    }
}

/// The text an agent starts from: more than one word, no NUL, at most [`BRIEF_MAX_BYTES`] bytes.
///
/// A lone word such as `update` could be read by `claude` as a subcommand, so it is refused. The
/// text is kept as given, with its spaces and line ends.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Brief(String);

impl Brief {
    /// Checks `text` and keeps it.
    ///
    /// # Errors
    ///
    /// Returns an [`IdError`] when `text` is empty or blank, holds a NUL, is one word, or is
    /// longer than [`BRIEF_MAX_BYTES`] bytes.
    pub fn parse(text: &str) -> Result<Self, IdError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(IdError::new("brief", "must not be empty"));
        }
        if text.contains('\0') {
            return Err(IdError::new("brief", "must not contain NUL"));
        }
        if !trimmed.contains(char::is_whitespace) {
            return Err(IdError::new("brief", "must be more than one word"));
        }
        if text.len() > BRIEF_MAX_BYTES {
            return Err(IdError::new("brief", "must be at most 64 KiB"));
        }
        Ok(Self(text.to_owned()))
    }

    /// The checked text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

string_serde!(Brief);

token! {
    /// The secret an agent proves itself with when it calls the host.
    AgentToken, "agent token"
}

token! {
    /// The secret a hook proves itself with when it delivers an event to the host.
    HookToken, "hook token"
}

#[cfg(test)]
mod tests {
    use std::fmt::Display;

    use super::*;

    /// Compiles only when `T` has no `Display` (an ambiguity otherwise): the tokens must never be
    /// printed by accident.
    trait AmbiguousIfDisplay<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousIfDisplay<()> for T {}
    impl<T: ?Sized + Display> AmbiguousIfDisplay<u8> for T {}

    #[test]
    fn pos_tokens_have_no_display() {
        <AgentToken as AmbiguousIfDisplay<_>>::check();
        <HookToken as AmbiguousIfDisplay<_>>::check();
    }

    #[test]
    fn pos_agent_name() {
        for s in ["demo", "a", "a-1", "1a", "0", &"a".repeat(40)] {
            assert!(AgentName::parse(s).is_ok(), "{s:?}");
        }
    }

    #[test]
    fn neg_agent_name() {
        for s in [
            "",
            "-a",
            "A",
            "a_b",
            "a b",
            "a\n",
            "é",
            "a/b",
            &"a".repeat(41),
        ] {
            assert!(AgentName::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn pos_each_role_has_its_default_model_and_it_parses() {
        let expected = [
            (ModelRole::Orchestrator, "claude-fable-5-1"),
            (ModelRole::Reasoner, "claude-opus-5-6"),
            (ModelRole::Builder, "claude-sonnet-5-6"),
            (ModelRole::Scout, "claude-haiku-5-5"),
        ];
        assert_eq!(expected.map(|(role, _)| role), ModelRole::ALL);
        for (role, id) in expected {
            let model = ModelId::default_for(role);
            assert_eq!(model.as_str(), id);
            assert_eq!(ModelId::parse(id), Ok(model));
        }
    }

    #[test]
    fn pos_project_key() {
        assert!(ProjectKey::parse("111b1182b4b056ca").is_ok());
        assert!(ProjectKey::parse("zzzzzzzzzzzzzzzz").is_ok());
    }

    #[test]
    fn pos_project_key_from_digest_is_its_hex_and_parses() {
        let key = ProjectKey::from_digest([0x11, 0x1b, 0x11, 0x82, 0xb4, 0xb0, 0x56, 0xca]);
        assert_eq!(key.as_str(), "111b1182b4b056ca");
        assert_eq!(ProjectKey::parse("111b1182b4b056ca"), Ok(key));
    }

    #[test]
    fn neg_project_key() {
        for s in [
            "111b1182b4b056c",
            "111b1182b4b056ca1",
            "111B1182B4B056CA",
            "",
            "111b1182b4b056c-",
            "111b1182b4b056ca\n",
        ] {
            assert!(ProjectKey::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn pos_model_id() {
        for s in [
            "claude-haiku-5-5",
            "opus",
            "sonnet[1m]",
            "opusplan",
            "haiku",
            "fable",
            "best",
            "claude-abc",
            "claude-opus-5-5[1m]",
            &format!("claude-{}", "a".repeat(60)),
        ] {
            assert!(ModelId::parse(s).is_ok(), "{s:?}");
        }
    }

    #[test]
    fn neg_model_id() {
        for s in [
            "gpt-4",
            "claude-x",
            "claude-haiku;rm",
            "",
            "opus[2m]",
            "opus[1m][1m]",
            "[1m]",
            "Claude-opus",
            "claude-ab",
            "claude-",
            "opus ",
            "opus\n",
            "sonnet[1M]",
            &format!("claude-{}", "a".repeat(61)),
        ] {
            assert!(ModelId::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn pos_agent_id_from_bytes() {
        assert_eq!(AgentId::from_bytes([0x11; 8]).as_str(), "1111111111111111");
        let bytes = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
        assert_eq!(AgentId::from_bytes(bytes).as_str(), "0123456789abcdef");
    }

    #[test]
    fn pos_agent_id_parse_round_trips_from_bytes() {
        let id = AgentId::from_bytes([0xde, 0xad, 0xbe, 0xef, 0x00, 0xff, 0x10, 0x01]);
        assert_eq!(AgentId::parse(id.as_str()), Ok(id));
    }

    #[test]
    fn neg_agent_id() {
        for s in [
            "111111111111111",
            "111111111111111g",
            "1111111111111111 ",
            "1111111111111111a",
            "ABCDEF0123456789",
            "",
        ] {
            assert!(AgentId::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn pos_agent_id_has_one_spelling() {
        for t in [
            "0000000000000000",
            "0000000000000005",
            "1111111111111111",
            "0123456789abcdef",
        ] {
            assert_eq!(AgentId::parse(t).unwrap().as_str(), t);
        }
    }

    #[test]
    fn neg_agent_id_refuses_pane_ids_and_other_spellings() {
        for t in [
            "%5",
            "%0",
            "",
            "111111111111111",
            "11111111111111111",
            "111111111111111A",
            " 1111111111111111",
            "1111111111111111 ",
            "1111111111111111\n",
            "11111111111111\u{0}1",
            "+111111111111111",
            "-111111111111111",
            "0x11111111111111",
            "1111111111111111;2",
        ] {
            assert!(AgentId::parse(t).is_err(), "{t:?}");
        }
    }

    #[test]
    fn pos_session_id_is_uuid_v4() {
        assert_eq!(
            SessionId::from_random([0x11; 16]).as_str(),
            "11111111-1111-4111-9111-111111111111"
        );
    }

    #[test]
    fn pos_session_id_sets_version_and_variant_whatever_the_bytes() {
        assert_eq!(
            SessionId::from_random([0x00; 16]).as_str(),
            "00000000-0000-4000-8000-000000000000"
        );
        assert_eq!(
            SessionId::from_random([0xff; 16]).as_str(),
            "ffffffff-ffff-4fff-bfff-ffffffffffff"
        );
        let id = SessionId::from_random([0xa5; 16]);
        assert_eq!(SessionId::parse(id.as_str()), Ok(id));
    }

    #[test]
    fn pos_session_id_parse() {
        assert!(SessionId::parse("11111111-1111-4111-8111-111111111111").is_ok());
    }

    #[test]
    fn neg_session_id_parse() {
        for s in [
            "",
            "11111111111141118111111111111111",
            "11111111-1111-4111-8111-11111111111",
            "11111111-1111-4111-8111-1111111111111",
            "11111111-1111-4111-8111-11111111111g",
            "11111111-1111-4111-8111-11111111111A",
            "11111111_1111-4111-8111-111111111111",
            "1111111-11111-4111-8111-111111111111",
            "11111111-1111-4111-8111-111111111111\n",
        ] {
            assert!(SessionId::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn pos_brief() {
        assert!(Brief::parse("say hello").is_ok());
        assert!(Brief::parse(&"a ".repeat(32_768)).is_ok());
        assert_eq!(BRIEF_MAX_BYTES, 65_536);
    }

    #[test]
    fn pos_brief_keeps_its_text_as_given() {
        let text = "  say hello\n\tto the host\n";
        assert_eq!(Brief::parse(text).unwrap().as_str(), text);
    }

    #[test]
    fn pos_brief_limit_counts_bytes_not_characters() {
        // 21_845 times "é " is 65_535 bytes, 21_846 times is 65_538 bytes.
        assert!(Brief::parse(&"é ".repeat(21_845)).is_ok());
        assert!(Brief::parse(&"é ".repeat(21_846)).is_err());
    }

    #[test]
    fn neg_brief() {
        // empty, blank, one word (could be read as a claude subcommand), NUL, 65_537 bytes
        let too_long = format!("{}x", "a ".repeat(32_768));
        for s in ["", "   ", "update", "a\0b c", &too_long] {
            assert!(Brief::parse(s).is_err(), "{:?}", s.len());
        }
    }

    #[test]
    fn neg_brief_one_word_with_whitespace_around_it() {
        for s in [" update ", "doctor\n", "\n\tdoctor", "mcp\r\n"] {
            assert!(Brief::parse(s).is_err(), "{s:?}");
        }
    }

    #[test]
    fn pos_token_hex_and_redacted_debug() {
        let t = AgentToken::from_bytes([0x11; 32]);
        assert_eq!(t.as_str().len(), 64);
        assert_eq!(format!("{t:?}"), "AgentToken(…)");
        assert!(t.ct_eq(&"11".repeat(32)));
    }

    #[test]
    fn pos_hook_token_hex_and_redacted_debug() {
        let t = HookToken::from_bytes([0xab; 32]);
        assert_eq!(t.as_str(), "ab".repeat(32));
        assert_eq!(format!("{t:?}"), "HookToken(…)");
        assert!(t.ct_eq(&"ab".repeat(32)));
    }

    #[test]
    fn neg_token() {
        assert!(AgentToken::parse(&"1".repeat(63)).is_err());
        assert!(AgentToken::parse(&"A".repeat(64)).is_err());
    }

    #[test]
    fn neg_hook_token() {
        for s in [
            "",
            &"1".repeat(63),
            &"1".repeat(65),
            &"g".repeat(64),
            &"F".repeat(64),
        ] {
            assert!(HookToken::parse(s).is_err(), "{}", s.len());
        }
        assert!(HookToken::parse(&"1".repeat(64)).is_ok());
    }

    #[test]
    fn pos_token_ct_eq_accepts_only_the_same_text() {
        let t = AgentToken::from_bytes([0x22; 32]);
        let same = "22".repeat(32);
        assert!(t.ct_eq(&same));
        let first_differs = format!("33{}", "22".repeat(31));
        let last_differs = format!("{}33", "22".repeat(31));
        assert!(!t.ct_eq(&first_differs));
        assert!(!t.ct_eq(&last_differs));
    }

    #[test]
    fn neg_token_ct_eq_refuses_other_lengths_and_the_empty_text() {
        let t = HookToken::from_bytes([0x22; 32]);
        assert!(!t.ct_eq(""));
        assert!(!t.ct_eq(&"22".repeat(31)));
        assert!(!t.ct_eq(&"22".repeat(33)));
    }

    #[test]
    fn neg_token_ct_eq_is_case_sensitive() {
        let t = HookToken::from_bytes([0xab; 32]);
        assert!(t.ct_eq(&"ab".repeat(32)));
        assert!(!t.ct_eq(&"AB".repeat(32)));
    }

    #[test]
    fn pos_token_debug_does_not_show_the_secret() {
        let t = AgentToken::from_bytes([0x5c; 32]);
        assert!(!format!("{t:?}").contains("5c"));
        assert!(!format!("{:#?}", Some(&t)).contains("5c"));
    }

    #[test]
    fn neg_id_error_does_not_echo_the_refused_text() {
        let secret = "SECRET-not-a-token";
        let message = AgentToken::parse(secret).unwrap_err().to_string();
        assert!(!message.contains("SECRET"), "{message}");
        let message = Brief::parse(&"x".repeat(70_000)).unwrap_err().to_string();
        assert!(message.len() < 200, "{message}");
    }

    #[test]
    fn pos_id_error_says_which_id_and_why() {
        let e = AgentName::parse("").unwrap_err();
        assert!(e.to_string().contains("agent name"), "{e}");
        let e = Brief::parse("update").unwrap_err();
        assert!(e.to_string().contains("one word"), "{e}");
        let e = Brief::parse("a\0b c").unwrap_err();
        assert!(e.to_string().contains("NUL"), "{e}");
    }

    #[test]
    fn pos_ids_serialize_as_plain_strings() {
        let name = AgentName::parse("demo").unwrap();
        assert_eq!(serde_json::to_string(&name).unwrap(), r#""demo""#);
        let id = AgentId::from_bytes([0x11; 8]);
        assert_eq!(serde_json::to_string(&id).unwrap(), r#""1111111111111111""#);
        let model = ModelId::parse("sonnet[1m]").unwrap();
        assert_eq!(serde_json::to_string(&model).unwrap(), r#""sonnet[1m]""#);
        let brief = Brief::parse("say hello").unwrap();
        assert_eq!(serde_json::to_string(&brief).unwrap(), r#""say hello""#);
        let key = ProjectKey::parse("111b1182b4b056ca").unwrap();
        assert_eq!(
            serde_json::to_string(&key).unwrap(),
            r#""111b1182b4b056ca""#
        );
        let session = SessionId::from_random([0x11; 16]);
        assert_eq!(
            serde_json::to_string(&session).unwrap(),
            r#""11111111-1111-4111-9111-111111111111""#
        );
    }

    #[test]
    fn pos_ids_deserialize_when_valid() {
        let name: AgentName = serde_json::from_str(r#""demo""#).unwrap();
        assert_eq!(name.as_str(), "demo");
        let brief: Brief = serde_json::from_str(r#""say\nhello""#).unwrap();
        assert_eq!(brief.as_str(), "say\nhello");
        let token: HookToken = serde_json::from_str(&format!("\"{}\"", "ab".repeat(32))).unwrap();
        assert!(token.ct_eq(&"ab".repeat(32)));
    }

    #[test]
    fn neg_ids_refuse_to_deserialize_when_invalid() {
        assert!(serde_json::from_str::<AgentName>(r#""-a""#).is_err());
        assert!(serde_json::from_str::<AgentName>("7").is_err());
        assert!(serde_json::from_str::<AgentName>("null").is_err());
        assert!(serde_json::from_str::<AgentId>(r#""111111111111111""#).is_err());
        assert!(serde_json::from_str::<ProjectKey>(r#""111B1182B4B056CA""#).is_err());
        assert!(serde_json::from_str::<ModelId>(r#""gpt-4""#).is_err());
        assert!(serde_json::from_str::<SessionId>(r#""not-a-uuid""#).is_err());
        assert!(serde_json::from_str::<Brief>(r#""update""#).is_err());
        assert!(serde_json::from_str::<Brief>(r#""a\u0000b c""#).is_err());
        assert!(serde_json::from_str::<AgentToken>(&format!("\"{}\"", "1".repeat(63))).is_err());
        assert!(serde_json::from_str::<HookToken>(&format!("\"{}\"", "G".repeat(64))).is_err());
    }

    #[test]
    fn pos_token_serde_round_trip_keeps_the_secret() {
        let token = AgentToken::from_bytes([0x7e; 32]);
        let text = serde_json::to_string(&token).unwrap();
        assert_eq!(text, format!("\"{}\"", "7e".repeat(32)));
        let back: AgentToken = serde_json::from_str(&text).unwrap();
        assert!(back.ct_eq(token.as_str()));
    }
}
