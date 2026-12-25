//! The closed choices of the settings, with their wire names, and the two groups that hold only
//! what the app does.

use serde::{Serialize, Serializer};
use serde_json::Value;

/// A closed choice of the settings: its wire names, read and written.
macro_rules! wire {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum $name {
            $($variant),+
        }

        impl $name {
            pub(super) fn read(value: &Value) -> Option<Self> {
                match value.as_str()? {
                    $($wire => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(match self {
                    $(Self::$variant => $wire),+
                })
            }
        }
    };
}

wire! {
    /// The colours of the page.
    Theme { System => "system", Light => "light", Dark => "dark" }
}

wire! {
    /// The sidebar, whole or as a rail of icons.
    Sidebar { Full => "full", Rail => "rail" }
}

wire! {
    /// How wide the page's content is.
    PageWidth { Full => "full", Compact => "compact" }
}

wire! {
    /// The height of the rows in lists.
    Density { Comfortable => "comfortable", Compact => "compact" }
}

wire! {
    /// What a session opens as.
    SessionView { Chat => "chat", Split => "split", Terminal => "terminal" }
}

wire! {
    /// What happens after a restart to the sessions that ran before it.
    AfterRestart { Ask => "ask", Resume => "resume", Nothing => "nothing" }
}

wire! {
    /// What draws the terminal.
    Engine { Xterm => "xterm", Ghostty => "ghostty" }
}

wire! {
    /// The colours of the terminal.
    TerminalTheme {
        Nika => "nika",
        CatppuccinLatte => "catppuccin-latte",
        CatppuccinFrappe => "catppuccin-frappe",
        CatppuccinMacchiato => "catppuccin-macchiato",
        CatppuccinMocha => "catppuccin-mocha",
        TokyoNightNight => "tokyo-night-night",
        TokyoNightStorm => "tokyo-night-storm",
        TokyoNightMoon => "tokyo-night-moon",
        TokyoNightDay => "tokyo-night-day",
    }
}

/// What the host does when it starts. It is only stored until sessions can be resumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Host {
    pub(crate) after_restart: AfterRestart,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            after_restart: AfterRestart::Ask,
        }
    }
}

/// What the app tells the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Notifications {
    /// An agent waits for the user.
    pub(crate) needs_you: bool,
    pub(crate) workflow_failed: bool,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            needs_you: true,
            workflow_failed: true,
        }
    }
}
