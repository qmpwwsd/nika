use nika_kernel::ids::AgentId;

use super::*;
use crate::shared::caller::AgentRole;

use Caller::{OutsideAgent, User, VerifiedApp};
use OpName::{
    AgentSpawn, Hello, HookDeliver, KindsList, KindsSave, ModelsList, ModesList, Ping, ProjectsAdd,
    ProjectsList, ProjectsRemove, ProjectsSettingsGet, ProjectsSettingsSet, SettingsGet,
    SettingsSet, Shutdown, SnapshotGet, Status, Subscribe, TemplatesList, Unsubscribe,
};

const PROJECT_OPS: [OpName; 5] = [
    ProjectsList,
    ProjectsAdd,
    ProjectsRemove,
    ProjectsSettingsGet,
    ProjectsSettingsSet,
];

const SETTINGS_OPS: [OpName; 8] = [
    SettingsGet,
    SettingsSet,
    OpName::NoticesSeen,
    ModelsList,
    ModesList,
    TemplatesList,
    KindsList,
    KindsSave,
];

const VIEW_OPS: [OpName; 3] = [SnapshotGet, Subscribe, Unsubscribe];

const READ_OPS: [OpName; 18] = [
    OpName::UsageSummary,
    OpName::CommandsList,
    OpName::HistoryPage,
    OpName::SubagentPage,
    OpName::ImageGet,
    OpName::ReportGet,
    OpName::PluginsList,
    OpName::PluginsInfo,
    OpName::SkillsList,
    OpName::SkillsInfo,
    OpName::ItemSet,
    OpName::SkillsPreview,
    OpName::SkillsApply,
    OpName::HiddenList,
    OpName::SessionRemove,
    OpName::SessionUnhide,
    OpName::GroupRemove,
    OpName::GroupUnhide,
];

const SESSION_OPS: [OpName; 4] = [
    OpName::SessionView,
    OpName::SessionResize,
    OpName::SessionKeys,
    OpName::SessionInput,
];

const ATTACH_OPS: [OpName; 1] = [OpName::SessionAttach];

/// What the app and the command line do with a running agent.
const CONTROL_OPS: [OpName; 2] = [OpName::SessionStop, OpName::SessionEnd];

/// One cell for each of `callers` with each of `ops`.
fn rows(callers: &[Caller], ops: &[OpName]) -> Vec<(Caller, OpName)> {
    callers
        .iter()
        .flat_map(|caller| ops.iter().map(|op| (caller.clone(), *op)))
        .collect()
}

fn agent(role: AgentRole) -> Caller {
    Caller::Agent {
        id: AgentId::from_bytes([0x11; 8]),
        role,
    }
}

fn orchestrator() -> Caller {
    agent(AgentRole::Orchestrator)
}

fn sub_orchestrator() -> Caller {
    agent(AgentRole::SubOrchestrator)
}

fn worker() -> Caller {
    agent(AgentRole::Agent)
}

fn hook() -> Caller {
    Caller::Hook {
        agent: AgentId::from_bytes([0x11; 8]),
    }
}

/// The `yes` cells of the table: the E1 ops written out, then the callers of the E2 ops and of
/// the E3.2 ops.
fn yes() -> Vec<(Caller, OpName)> {
    let mut cells = e1_yes().to_vec();
    cells.extend(rows(&[VerifiedApp, User], &PROJECT_OPS));
    cells.extend(rows(&[VerifiedApp], &SETTINGS_OPS));
    cells.extend(rows(&[VerifiedApp], &VIEW_OPS));
    cells.extend(rows(&[VerifiedApp], &READ_OPS));
    cells.extend(rows(&[VerifiedApp], &SESSION_OPS));
    cells.extend(rows(&[User], &ATTACH_OPS));
    cells.extend(rows(&[VerifiedApp, User], &CONTROL_OPS));
    cells
}

/// The `no` cells of the table: the E1 ops written out, then every other caller of the E2 ops,
/// of the E3.2 ops and of the E4.2 ops.
fn no() -> Vec<(Caller, OpName)> {
    let mut cells = e1_no().to_vec();
    let agents = [
        orchestrator(),
        sub_orchestrator(),
        worker(),
        hook(),
        OutsideAgent,
    ];
    cells.extend(rows(&agents, &PROJECT_OPS));
    cells.extend(rows(&[User], &SETTINGS_OPS));
    cells.extend(rows(&agents, &SETTINGS_OPS));
    cells.extend(rows(&[User], &VIEW_OPS));
    cells.extend(rows(&agents, &VIEW_OPS));
    cells.extend(rows(&[User], &READ_OPS));
    cells.extend(rows(&agents, &READ_OPS));
    cells.extend(rows(&[User], &SESSION_OPS));
    cells.extend(rows(&agents, &SESSION_OPS));
    cells.extend(rows(&[VerifiedApp], &ATTACH_OPS));
    cells.extend(rows(&agents, &ATTACH_OPS));
    cells.extend(rows(&agents, &CONTROL_OPS));
    cells
}

fn e1_yes() -> [(Caller, OpName); 19] {
    [
        (VerifiedApp, Hello),
        (User, Hello),
        (orchestrator(), Hello),
        (sub_orchestrator(), Hello),
        (worker(), Hello),
        (hook(), Hello),
        (OutsideAgent, Hello),
        (VerifiedApp, Ping),
        (User, Ping),
        (VerifiedApp, Status),
        (User, Status),
        (orchestrator(), Status),
        (sub_orchestrator(), Status),
        (worker(), Status),
        (OutsideAgent, Status),
        (VerifiedApp, Shutdown),
        (VerifiedApp, AgentSpawn),
        (User, AgentSpawn),
        (hook(), HookDeliver),
    ]
}

fn e1_no() -> [(Caller, OpName); 23] {
    [
        (orchestrator(), Ping),
        (sub_orchestrator(), Ping),
        (worker(), Ping),
        (hook(), Ping),
        (OutsideAgent, Ping),
        (hook(), Status),
        (User, Shutdown),
        (orchestrator(), Shutdown),
        (sub_orchestrator(), Shutdown),
        (worker(), Shutdown),
        (hook(), Shutdown),
        (OutsideAgent, Shutdown),
        (orchestrator(), AgentSpawn),
        (sub_orchestrator(), AgentSpawn),
        (worker(), AgentSpawn),
        (hook(), AgentSpawn),
        (OutsideAgent, AgentSpawn),
        (VerifiedApp, HookDeliver),
        (User, HookDeliver),
        (orchestrator(), HookDeliver),
        (sub_orchestrator(), HookDeliver),
        (worker(), HookDeliver),
        (OutsideAgent, HookDeliver),
    ]
}

#[test]
fn pos_caps_table_yes_cells() {
    for (caller, op) in yes() {
        assert!(allowed(&caller, op), "{caller:?} {op:?}");
    }
}

#[test]
fn neg_caps_table_no_cells() {
    for (caller, op) in no() {
        assert!(!allowed(&caller, op), "{caller:?} {op:?}");
    }
}

#[test]
fn pos_project_ops_are_for_the_app_and_the_user() {
    for op in PROJECT_OPS {
        assert!(allowed(&VerifiedApp, op));
        assert!(allowed(&User, op));
        for c in [
            orchestrator(),
            sub_orchestrator(),
            worker(),
            OutsideAgent,
            hook(),
        ] {
            assert!(!allowed(&c, op), "{op:?}");
        }
    }
}

#[test]
fn pos_settings_ops_are_for_the_app_only() {
    for op in SETTINGS_OPS {
        assert!(allowed(&VerifiedApp, op));
        for c in [
            User,
            orchestrator(),
            sub_orchestrator(),
            worker(),
            OutsideAgent,
            hook(),
        ] {
            assert!(!allowed(&c, op), "{op:?}");
        }
    }
}

#[test]
fn neg_only_the_app_may_say_seen() {
    assert!(allowed(&VerifiedApp, OpName::NoticesSeen));
    for c in [
        User,
        orchestrator(),
        sub_orchestrator(),
        worker(),
        OutsideAgent,
        hook(),
    ] {
        assert!(!allowed(&c, OpName::NoticesSeen), "{c:?}");
    }
}

#[test]
fn neg_the_list_of_sessions_is_for_the_app_only() {
    for op in VIEW_OPS {
        assert!(allowed(&VerifiedApp, op));
        for c in [
            User,
            orchestrator(),
            sub_orchestrator(),
            worker(),
            OutsideAgent,
            hook(),
        ] {
            assert!(!allowed(&c, op), "{op:?}");
        }
    }
}

#[test]
fn neg_the_read_ops_are_for_the_app_only() {
    for op in READ_OPS {
        assert!(allowed(&VerifiedApp, op));
        for c in [
            User,
            orchestrator(),
            sub_orchestrator(),
            worker(),
            OutsideAgent,
            hook(),
        ] {
            assert!(!allowed(&c, op), "{op:?}");
        }
    }
}

#[test]
fn neg_app_never_gets_hook_deliver_and_cli_never_gets_shutdown() {
    assert!(!allowed(&VerifiedApp, HookDeliver));
    assert!(!allowed(&User, Shutdown));
}

#[test]
fn neg_caps_table_covers_every_cell_once() {
    let callers: [Caller; 7] = [
        VerifiedApp,
        User,
        orchestrator(),
        sub_orchestrator(),
        worker(),
        hook(),
        OutsideAgent,
    ];
    let e1: [OpName; 6] = [Hello, Ping, Status, Shutdown, AgentSpawn, HookDeliver];
    let ops: Vec<OpName> = e1
        .into_iter()
        .chain(PROJECT_OPS)
        .chain(SETTINGS_OPS)
        .chain(VIEW_OPS)
        .chain(READ_OPS)
        .chain(SESSION_OPS)
        .chain(ATTACH_OPS)
        .chain(CONTROL_OPS)
        .collect();
    assert_eq!(ops.len(), 47);
    let cells: Vec<(Caller, OpName)> = yes().into_iter().chain(no()).collect();
    assert_eq!(cells.len(), 329);
    for caller in &callers {
        for &op in &ops {
            let listed = cells.iter().filter(|(c, o)| c == caller && *o == op);
            assert_eq!(listed.count(), 1, "{caller:?} {op:?}");
        }
    }
}
