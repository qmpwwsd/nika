//! Which screen the user's terminal is on, as far as the bytes written to it say.
//!
//! Mode 1049 is the only alternate-screen mode that the host's filter lets through; it stands
//! alone or in a list, as `CSI ? 1049 h` or `CSI ? 1049 ; 25 l`. A sequence may be cut anywhere
//! between two writes.

const ESC: u8 = 0x1b;

/// Where the reader is in a sequence.
#[derive(Default)]
enum At {
    #[default]
    Ground,
    Escape,
    /// Behind `CSI`: whether a `?` came, the number being read, and whether 1049 was in the list.
    Csi {
        private: bool,
        number: u16,
        named: bool,
    },
}

/// Reads the written bytes for switches of the alternate screen.
#[derive(Default)]
pub(super) struct AltScreen {
    at: At,
    /// The last switch; `None` while there was none.
    on: Option<bool>,
}

impl AltScreen {
    /// Whether the last switch entered the alternate screen. With no switch at all the terminal
    /// is on the main one: `attach` never turns the other on, and a stream starts with the switch.
    pub(super) fn entered(&self) -> bool {
        self.on == Some(true)
    }

    pub(super) fn read(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.byte(byte);
        }
    }

    fn byte(&mut self, byte: u8) {
        self.at = match (std::mem::take(&mut self.at), byte) {
            (_, ESC) => At::Escape,
            (At::Escape, b'[') => At::Csi {
                private: false,
                number: 0,
                named: false,
            },
            (At::Csi { number, named, .. }, b'?') => At::Csi {
                private: true,
                number,
                named,
            },
            (
                At::Csi {
                    private,
                    number,
                    named,
                },
                b'0'..=b'9',
            ) => At::Csi {
                private,
                number: number
                    .saturating_mul(10)
                    .saturating_add(u16::from(byte - b'0')),
                named,
            },
            (
                At::Csi {
                    private,
                    number,
                    named,
                },
                b';',
            ) => At::Csi {
                private,
                number: 0,
                named: named || number == 1049,
            },
            (
                At::Csi {
                    private: true,
                    number,
                    named,
                },
                b'h' | b'l',
            ) => {
                if named || number == 1049 {
                    self.on = Some(byte == b'h');
                }
                At::Ground
            }
            _ => At::Ground,
        };
    }
}
