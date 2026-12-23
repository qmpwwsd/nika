//! Tests of the settings' `set_item` use case.

use std::sync::Arc;

use nika_kernel::error::ConflictReason;
use nika_kernel::ids::{SkillName, SkillState};

use crate::features::projects::ItemChange;
use crate::features::settings::app::SettingsService;
use crate::features::settings::infra::section::SettingsSection;
use crate::shared::clock::FakeClock;
use crate::shared::config_fixture::ConfigDir;
use crate::shared::pipeline::conflict;

fn service(dir: &ConfigDir) -> SettingsService {
    let store = dir.store(vec![Arc::new(SettingsSection)], Arc::new(FakeClock::new()));
    SettingsService::new(Arc::new(store))
}

fn skill(state: Option<SkillState>) -> ItemChange {
    ItemChange::Skill(SkillName::parse("mine").unwrap(), state)
}

#[test]
fn pos_the_states_after_the_change_are_given() {
    let dir = ConfigDir::new();
    let service = service(&dir);

    let states = service
        .set_item(&skill(Some(SkillState::NameOnly)), None)
        .unwrap();

    assert_eq!(
        states.skills.values().collect::<Vec<_>>(),
        [&SkillState::NameOnly]
    );
    assert_eq!(service.items(), states);
}

#[test]
fn neg_an_unfound_item_gets_no_entry() {
    let dir = ConfigDir::new();
    let change = skill(Some(SkillState::Off));

    let answer = service(&dir).set_item(&change, Some(ConflictReason::SkillMissing));

    assert_eq!(answer, Err(conflict(ConflictReason::SkillMissing, None)));
    assert_eq!(dir.config(), None);
}
