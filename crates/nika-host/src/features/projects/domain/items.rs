//! A change of the state of one plugin or skill, at either level.

use std::collections::BTreeMap;

use nika_kernel::error::{ConflictReason, ErrorBody};
use nika_kernel::ids::{PluginName, PluginState, SkillName, SkillState};

use crate::shared::fields::{ITEMS_MAX, ItemsError};
use crate::shared::pipeline::{conflict, invalid_field};

/// A change of the state of one item; `None` clears it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ItemChange {
    Plugin(PluginName, Option<PluginState>),
    Skill(SkillName, Option<SkillState>),
}

impl ItemChange {
    /// Makes the change in the two maps of one level. `unfound` says why nika cannot find the
    /// item, when it cannot: such an item gets a state only where it has one already.
    ///
    /// # Errors
    ///
    /// `conflict` with `unfound` for a new entry of an item that was not found, and `invalid`
    /// for a new entry in a map of [`ITEMS_MAX`].
    pub(crate) fn apply(
        &self,
        plugins: &mut BTreeMap<PluginName, PluginState>,
        skills: &mut BTreeMap<SkillName, SkillState>,
        unfound: Option<ConflictReason>,
    ) -> Result<(), ErrorBody> {
        match self {
            Self::Plugin(name, state) => change(plugins, name, *state, unfound),
            Self::Skill(name, state) => change(skills, name, *state, unfound),
        }
    }
}

fn change<N: Ord + Clone, S>(
    map: &mut BTreeMap<N, S>,
    name: &N,
    state: Option<S>,
    unfound: Option<ConflictReason>,
) -> Result<(), ErrorBody> {
    let Some(state) = state else {
        map.remove(name);
        return Ok(());
    };
    if !map.contains_key(name) {
        if let Some(reason) = unfound {
            return Err(conflict(reason, None));
        }
        if map.len() >= ITEMS_MAX {
            return Err(invalid_field("name", ItemsError::TooMany.why()));
        }
    }
    map.insert(name.clone(), state);
    Ok(())
}
