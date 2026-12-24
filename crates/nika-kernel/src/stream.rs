//! The frames of a terminal's stream (`session.view`) and the arguments of the ops that size it.
//!
//! After the OK answer of the op the connection carries only these, each in a frame of its own:
//! [`Down`] to the client and [`Up`] from it. Bytes are base64 on the wire.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::AgentId;

/// The program has ended.
pub const END_EXITED: &str = "exited";
/// The screen is unavailable.
pub const END_UNAVAILABLE: &str = "screen-unavailable";
/// The client asked to leave. Only `session.attach` says it.
pub const END_DETACHED: &str = "detached";
/// The program does not read what is typed. Only `session.attach` says it.
pub const END_INPUT_BLOCKED: &str = "input-blocked";

/// The bytes of one [`Up::In`], at most.
pub const IN_MAX: usize = 65_536;

/// What goes to the client. It holds screen text: `Debug` gives its length.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Down {
    /// The screen is drawn anew at this size; the `out` frames that follow draw it.
    Repaint {
        /// The columns.
        cols: u16,
        /// The rows.
        rows: u16,
    },
    /// Bytes of the terminal.
    Out {
        /// The bytes.
        #[serde(with = "as_base64")]
        data: Vec<u8>,
    },
    /// The last frame: nothing more comes.
    End {
        /// One of the `END_` texts.
        reason: String,
    },
}

/// What comes from the client. It holds typed bytes: `Debug` gives their length.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case", deny_unknown_fields)]
pub enum Up {
    /// Typed bytes. An app view takes none.
    In {
        /// The bytes.
        #[serde(with = "as_base64")]
        data: Vec<u8>,
    },
    /// The size the client wants.
    Size {
        /// The columns.
        cols: u16,
        /// The rows.
        rows: u16,
    },
    /// The client leaves.
    Detach,
}

impl fmt::Debug for Down {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Repaint { cols, rows } => f
                .debug_struct("Repaint")
                .field("cols", cols)
                .field("rows", rows)
                .finish(),
            Self::Out { data } => f.debug_struct("Out").field("data", &data.len()).finish(),
            Self::End { reason } => f.debug_struct("End").field("reason", reason).finish(),
        }
    }
}

impl fmt::Debug for Up {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::In { data } => f.debug_struct("In").field("data", &data.len()).finish(),
            Self::Size { cols, rows } => f
                .debug_struct("Size")
                .field("cols", cols)
                .field("rows", rows)
                .finish(),
            Self::Detach => f.write_str("Detach"),
        }
    }
}

/// The arguments of `session.view` and of `session.resize`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewArgs {
    /// Whose terminal.
    pub agent: AgentId,
    /// The columns.
    pub cols: u16,
    /// The rows.
    pub rows: u16,
}

/// Bytes as a base64 text.
mod as_base64 {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::base64;

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&base64::encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(from)?;
        base64::decode(&text).ok_or_else(|| D::Error::custom("not base64"))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{from_str, to_string};

    use super::*;
    use crate::ids::AgentId;

    /// Both ways: `frame` writes as `text`, and `text` reads as `frame`.
    fn fixed_down(frame: &Down, text: &str) {
        assert_eq!(to_string(frame).unwrap(), text);
        assert_eq!(&from_str::<Down>(text).unwrap(), frame);
    }

    fn fixed_up(frame: &Up, text: &str) {
        assert_eq!(to_string(frame).unwrap(), text);
        assert_eq!(&from_str::<Up>(text).unwrap(), frame);
    }

    #[test]
    fn pos_stream_frames_have_fixed_forms() {
        fixed_down(
            &Down::Repaint { cols: 80, rows: 24 },
            r#"{"k":"repaint","cols":80,"rows":24}"#,
        );
        fixed_down(
            &Down::Out {
                data: b"hi".to_vec(),
            },
            r#"{"k":"out","data":"aGk="}"#,
        );
        fixed_down(
            &Down::End {
                reason: END_EXITED.to_owned(),
            },
            r#"{"k":"end","reason":"exited"}"#,
        );
        fixed_up(
            &Up::In {
                data: vec![0xfb, 0xff, 0xbf],
            },
            r#"{"k":"in","data":"+/+/"}"#,
        );
        fixed_up(
            &Up::Size { cols: 80, rows: 24 },
            r#"{"k":"size","cols":80,"rows":24}"#,
        );
        fixed_up(&Up::Detach, r#"{"k":"detach"}"#);
        assert_eq!(
            [END_EXITED, END_UNAVAILABLE, END_DETACHED, END_INPUT_BLOCKED],
            ["exited", "screen-unavailable", "detached", "input-blocked"]
        );
        assert_eq!(IN_MAX, 65_536);
    }

    #[test]
    fn neg_bad_base64_and_unknown_kinds_do_not_parse() {
        for text in [
            r#"{"k":"in","data":"*"}"#,
            r#"{"k":"in","data":"aGk"}"#,
            r#"{"k":"in","data":[104]}"#,
            r#"{"k":"in"}"#,
            r#"{"k":"key"}"#,
            r#"{"data":"aGk="}"#,
            r#"{"k":"size","cols":80}"#,
            r#"{"k":"size","cols":65536,"rows":24}"#,
            r#"{"k":"size","cols":80,"rows":24,"force":true}"#,
        ] {
            assert!(from_str::<Up>(text).is_err(), "{text}");
        }
        assert!(from_str::<Down>(r#"{"k":"out","data":"*"}"#).is_err());
    }

    #[test]
    fn neg_the_debug_text_of_a_frame_holds_no_byte() {
        let typed = Up::In {
            data: b"secret".to_vec(),
        };
        let shown = Down::Out {
            data: b"screen!".to_vec(),
        };

        assert_eq!(format!("{typed:?}"), "In { data: 6 }");
        assert_eq!(format!("{shown:?}"), "Out { data: 7 }");
        // The frames with no bytes keep their fields.
        assert_eq!(
            format!("{:?}", Up::Size { cols: 80, rows: 24 }),
            "Size { cols: 80, rows: 24 }"
        );
        assert_eq!(format!("{:?}", Up::Detach), "Detach");
        assert_eq!(
            format!("{:?}", Down::Repaint { cols: 80, rows: 24 }),
            "Repaint { cols: 80, rows: 24 }"
        );
        let end = Down::End {
            reason: END_EXITED.to_owned(),
        };
        assert_eq!(format!("{end:?}"), r#"End { reason: "exited" }"#);
    }

    #[test]
    fn pos_view_args_name_an_agent_and_a_size() {
        let args = ViewArgs {
            agent: AgentId::from_bytes([0x11; 8]),
            cols: 80,
            rows: 24,
        };
        let text = to_string(&args).unwrap();
        assert_eq!(text, r#"{"agent":"1111111111111111","cols":80,"rows":24}"#);
        assert_eq!(from_str::<ViewArgs>(&text).unwrap(), args);
    }
}
