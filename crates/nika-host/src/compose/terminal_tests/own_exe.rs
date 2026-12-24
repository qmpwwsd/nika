//! The program a test gives the host as its own is the one an agent is handed, so it has to pass
//! the check of the folder chain (S12). The two cases differ only in the rights of its folder.

use std::path::Path;

use nika_kernel::error::ErrorCode;

use super::{Agents, programs_in};

/// Lets every user write in `folder`.
fn others_can_write(folder: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o777)).unwrap();
    }
    #[cfg(windows)]
    {
        // `DELETE`, the right the check refuses in any folder of the chain.
        nika_platform::testing::windows::grant_to_everyone(folder, 0x0001_0000).unwrap();
    }
}

#[test]
fn pos_an_agent_starts_with_a_given_program_in_a_trusted_folder() {
    let mut agents = Agents::start_with(|temp| Some(programs_in(&temp.join("b"))));

    let answer = agents.ask_spawn("fake tui now");

    assert!(answer.is_ok(), "{answer:?}");
}

#[test]
fn neg_a_given_program_in_a_folder_others_can_write_starts_no_agent() {
    let mut agents = Agents::start_with(|temp| {
        let folder = temp.join("b");
        let own = programs_in(&folder);
        others_can_write(&folder);
        Some(own)
    });

    let answer = agents.ask_spawn("fake tui now");

    assert_eq!(answer, Err(ErrorCode::Unavailable));
}
