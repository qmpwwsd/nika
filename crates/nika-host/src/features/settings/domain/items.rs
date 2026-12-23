//! Which state each plugin and skill is in for one project: the project's own entry, else the
//! one of the settings for every project.

use std::collections::BTreeMap;

use nika_kernel::view::{Effective, EffectiveStates, ItemStates, StateFrom};

/// The state of every item that `settings` or `own` has an entry for; `own`'s entry wins.
pub(crate) fn effective(settings: &ItemStates, own: &ItemStates) -> EffectiveStates {
    EffectiveStates {
        plugins: merged(&settings.plugins, &own.plugins),
        skills: merged(&settings.skills, &own.skills),
    }
}

fn merged<K: Clone + Ord, S: Copy>(
    settings: &BTreeMap<K, S>,
    own: &BTreeMap<K, S>,
) -> BTreeMap<K, Effective<S>> {
    let from = |from| {
        move |(name, state): (&K, &S)| {
            (
                name.clone(),
                Effective {
                    state: *state,
                    from,
                },
            )
        }
    };
    settings
        .iter()
        .map(from(StateFrom::Settings))
        .chain(own.iter().map(from(StateFrom::Project)))
        .collect()
}

#[cfg(test)]
mod tests {
    use nika_kernel::view::{Effective, ItemStates, StateFrom};
    use serde_json::{Value, json};

    use super::*;

    fn states(value: Value) -> ItemStates {
        serde_json::from_value(value).unwrap()
    }

    fn plain<S: Copy>(of: &Effective<S>) -> (S, StateFrom) {
        (of.state, of.from)
    }

    #[test]
    fn pos_effective_states() {
        let settings = states(json!({
            "plugins": {"a@m": "on", "b@m": "off"},
            "skills": {"one": "off"},
        }));
        let own = states(json!({
            "plugins": {"b@m": "on", "c@m": "off"},
            "skills": {"two": "name-only"},
        }));

        let got = effective(&settings, &own);

        let expected = json!({
            "plugins": {
                "a@m": {"state": "on", "from": "settings"},
                "b@m": {"state": "on", "from": "project"},
                "c@m": {"state": "off", "from": "project"},
            },
            "skills": {
                "one": {"state": "off", "from": "settings"},
                "two": {"state": "name-only", "from": "project"},
            },
        });
        assert_eq!(serde_json::to_value(&got).unwrap(), expected);
        assert_eq!(got.plugins.values().map(plain).count(), 3);
    }

    #[test]
    fn neg_an_item_with_no_entry_has_no_state() {
        let got = effective(&ItemStates::default(), &ItemStates::default());

        assert!(got.plugins.is_empty());
        assert!(got.skills.is_empty());
    }
}
