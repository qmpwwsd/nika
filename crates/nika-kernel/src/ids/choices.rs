//! The closed choices of the wire: permission modes, plugin and skill states, model roles and
//! kind icons.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::IdError;

/// The kinds every project has, in the order the spawn sheet lists them.
pub const BUILTIN_KINDS: [&str; 7] = [
    "coder", "reviewer", "tester", "designer", "scout", "writer", "agent",
];

/// An enum whose values have wire names: `ALL`, `parse`, `as_str` and serde as the name. A name
/// after `never` is refused as "never allowed".
macro_rules! choice {
    (
        $(#[$meta:meta])*
        $name:ident, $what:literal, $rule:literal $(, never $banned:literal)?,
        { $($(#[$variant_meta:meta])* $variant:ident => $wire:literal),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($(#[$variant_meta])* $variant),+
        }

        impl $name {
            /// Every value, in the order of the list.
            pub const ALL: [Self; [$($wire),+].len()] = [$(Self::$variant),+];

            /// Reads a wire name.
            ///
            /// # Errors
            ///
            /// Returns an [`IdError`] when `text` names no value.
            pub fn parse(text: &str) -> Result<Self, IdError> {
                match text {
                    $($wire => Ok(Self::$variant),)+
                    $($banned => Err(IdError::new($what, "never allowed")),)?
                    _ => Err(IdError::new($what, $rule)),
                }
            }

            /// The wire name.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }
        }

        string_serde!($name);
    };
}

choice! {
    /// The permission mode Claude starts in. `bypassPermissions` is not one of them.
    PermissionMode, "permission mode",
    "must be default, manual, acceptEdits, plan, auto or dontAsk",
    never "bypassPermissions",
    {
        /// No `--permission-mode` flag.
        Default => "default",
        /// Claude asks before each action.
        Manual => "manual",
        /// File edits pass without a question.
        AcceptEdits => "acceptEdits",
        /// Claude plans and changes nothing.
        Plan => "plan",
        /// A check reviews each action.
        Auto => "auto",
        /// An action that would ask is refused.
        DontAsk => "dontAsk",
    }
}

choice! {
    /// Claude's state of a user or project skill.
    SkillState, "skill state", "must be on, name-only, user-invocable-only or off",
    {
        /// Claude may use it.
        On => "on",
        /// Claude sees its name only.
        NameOnly => "name-only",
        /// Only the user may start it.
        UserInvocableOnly => "user-invocable-only",
        /// Not loaded.
        Off => "off",
    }
}

choice! {
    /// Claude's state of a plugin.
    PluginState, "plugin state", "must be on or off",
    {
        /// Loaded.
        On => "on",
        /// Not loaded.
        Off => "off",
    }
}

choice! {
    /// The role a model fills in a project. Roles order as they are listed here.
    #[derive(PartialOrd, Ord)]
    ModelRole, "model role", "must be orchestrator, reasoner, builder or scout",
    {
        /// Splits work and integrates the results.
        Orchestrator => "orchestrator",
        /// Designs, plans and analyses.
        Reasoner => "reasoner",
        /// Implements and tests.
        Builder => "builder",
        /// Read-only recon.
        Scout => "scout",
    }
}

choice! {
    /// The icon of an agent kind, from the fixed grid of the page.
    KindIcon, "kind icon", "must be one of the icons of the grid",
    {
        /// `edit`
        Edit => "edit",
        /// `check`
        Check => "check",
        /// `eye`
        Eye => "eye",
        /// `search`
        Search => "search",
        /// `pencil`
        Pencil => "pencil",
        /// `layers`
        Layers => "layers",
        /// `zap`
        Zap => "zap",
        /// `shield`
        Shield => "shield",
        /// `terminal`
        Terminal => "terminal",
        /// `activity`
        Activity => "activity",
        /// `reports`
        Reports => "reports",
        /// `tag`
        Tag => "tag",
        /// `message`
        Message => "message",
        /// `archive`
        Archive => "archive",
        /// `bot`
        Bot => "bot",
        /// `map`
        Map => "map",
    }
}

#[cfg(test)]
mod tests;
