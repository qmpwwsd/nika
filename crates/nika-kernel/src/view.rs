//! What the app is shown: the wire shapes of the host's views (Decision D-12).

use serde::{Deserialize, Serialize};

/// Who spoke last in a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    /// The person, or whatever wrote as the user.
    User,
    /// Claude.
    Assistant,
}

#[cfg(test)]
mod tests {
    use super::Speaker;

    #[test]
    fn pos_a_speaker_is_one_lower_case_word_on_the_wire() {
        for (speaker, word) in [
            (Speaker::User, "\"user\""),
            (Speaker::Assistant, "\"assistant\""),
        ] {
            assert_eq!(serde_json::to_string(&speaker).unwrap(), word);
            assert_eq!(serde_json::from_str::<Speaker>(word).unwrap(), speaker);
        }
    }

    #[test]
    fn neg_another_word_is_no_speaker() {
        for word in ["\"User\"", "\"system\"", "\"\""] {
            assert!(serde_json::from_str::<Speaker>(word).is_err(), "{word}");
        }
    }
}
