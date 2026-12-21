//! What only a test build has: `_host --test-config <json>`, and on Windows a pipe name for each
//! state folder.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use nika_host::Transport;
use nika_kernel::ids::ProjectKey;
use nika_kernel::proto::Proto;
#[cfg(windows)]
use nika_platform::paths::{Paths, pipe_base_name};
use serde::Deserialize;

use crate::args::Timing;

/// How Claude reaches the host with its hooks, as a test names it.
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum TransportName {
    H1,
    H2,
}

impl From<TransportName> for Transport {
    fn from(name: TransportName) -> Self {
        match name {
            TransportName::H1 => Self::H1,
            TransportName::H2 => Self::H2,
        }
    }
}

/// The JSON after `--test-config`. A key that is left out keeps the host's own value.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestConfig {
    idle_ms: Option<u64>,
    inode_ms: Option<u64>,
    proto: Option<Proto>,
    /// The real path of the program to take for the desktop app, used as it is given.
    app_exe: Option<PathBuf>,
    /// How long a connection that is not the app's may send nothing: not `idle_ms`, which is the
    /// host's own idle exit.
    conn_idle_ms: Option<u64>,
    /// How long the host keeps a permission request of an agent before it lets it go with `{}`.
    hold_ms: Option<u64>,
    /// The projects the host knows: pairs of a project key and the folder of its files, which an
    /// `agent.spawn` names by key.
    projects: Option<Vec<(ProjectKey, PathBuf)>>,
    /// `h1` (the default: Claude posts its hooks to the host's port) or `h2`.
    transport: Option<TransportName>,
}

/// The base name of the pipe in a test build: one for each state folder. The release name is one
/// for the whole user, so tests that run beside each other (or beside a real host) would meet.
#[cfg(windows)]
pub(crate) fn pipe_base(paths: &Paths) -> String {
    pipe_base_name(&format!("test:{}", paths.state.display()))
}

/// Reads what follows `_host`: exactly `--test-config` and its JSON.
pub(crate) fn parse(rest: &[OsString]) -> Option<Timing> {
    let [flag, json] = rest else {
        return None;
    };
    if flag != "--test-config" {
        return None;
    }
    let config: TestConfig = serde_json::from_str(json.to_str()?).ok()?;
    let own = Timing::default();
    Some(Timing {
        idle_exit: config.idle_ms.map_or(own.idle_exit, Duration::from_millis),
        inode_check_every: config
            .inode_ms
            .map_or(own.inode_check_every, Duration::from_millis),
        proto: config.proto.unwrap_or(own.proto),
        app_exe: config.app_exe.or(own.app_exe),
        conn_idle: config
            .conn_idle_ms
            .map_or(own.conn_idle, Duration::from_millis),
        hold_timeout: config
            .hold_ms
            .map_or(own.hold_timeout, Duration::from_millis),
        transport: config.transport.map_or(own.transport, Transport::from),
        projects: config.projects.unwrap_or(own.projects),
    })
}

#[cfg(test)]
mod tests {
    use nika_kernel::proto::PROTO;

    use super::*;

    fn words(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn pos_test_config_keys_change_the_timing() {
        let json = r#"{"idle_ms": 200, "inode_ms": 100, "proto": [2, 0]}"#;
        let timing = parse(&words(&["--test-config", json]));
        let wanted = Timing {
            idle_exit: Duration::from_millis(200),
            inode_check_every: Duration::from_millis(100),
            proto: Proto(2, 0),
            app_exe: None,
            conn_idle: Timing::default().conn_idle,
            hold_timeout: Timing::default().hold_timeout,
            transport: Transport::H1,
            projects: Vec::new(),
        };
        assert_eq!(timing, Some(wanted));
    }

    #[test]
    fn pos_test_config_projects_and_transport_are_used() {
        let json = r#"{"projects": [["2222222222222222", "/srv/one"], ["3333333333333333", "/srv/two"]], "transport": "h2"}"#;

        let timing = parse(&words(&["--test-config", json])).unwrap();

        assert_eq!(timing.transport, Transport::H2);
        assert_eq!(
            timing.projects,
            [
                (
                    ProjectKey::parse("2222222222222222").unwrap(),
                    PathBuf::from("/srv/one")
                ),
                (
                    ProjectKey::parse("3333333333333333").unwrap(),
                    PathBuf::from("/srv/two")
                ),
            ]
        );
        // What the keys leave out keeps the host's own value.
        assert_eq!(timing.idle_exit, Timing::default().idle_exit);
    }

    #[test]
    fn pos_a_host_with_no_projects_key_has_no_project_and_h1() {
        let timing = parse(&words(&["--test-config", r#"{"idle_ms": 5}"#])).unwrap();
        assert_eq!(timing.projects, Vec::new());
        assert_eq!(timing.transport, Transport::H1);
        let named = parse(&words(&["--test-config", r#"{"transport": "h1"}"#])).unwrap();
        assert_eq!(named.transport, Transport::H1);
    }

    #[test]
    fn neg_test_config_projects_or_transport_of_the_wrong_shape_is_refused() {
        for json in [
            r#"{"projects": "2222222222222222"}"#,
            r#"{"projects": {"2222222222222222": "/srv/one"}}"#,
            r#"{"projects": [["2222222222222222"]]}"#,
            r#"{"projects": [["2222222222222222", 1]]}"#,
            r#"{"projects": [["too-short", "/srv/one"]]}"#,
            r#"{"projects": [["2222222222222222", "/srv/one", "x"]]}"#,
            r#"{"transport": "h3"}"#,
            r#"{"transport": "H2"}"#,
            r#"{"transport": 2}"#,
            r#"{"transport": null, "transports": "h2"}"#,
        ] {
            assert_eq!(parse(&words(&["--test-config", json])), None, "{json}");
        }
    }

    #[test]
    fn pos_test_config_conn_idle_ms_is_used_and_leaves_the_hosts_idle_exit() {
        let timing = parse(&words(&["--test-config", r#"{"conn_idle_ms": 200}"#])).unwrap();
        assert_eq!(timing.conn_idle, Duration::from_millis(200));
        assert_eq!(timing.idle_exit, Timing::default().idle_exit);
    }

    #[test]
    fn pos_test_config_hold_ms_is_used_and_leaves_the_hosts_other_times() {
        let timing = parse(&words(&["--test-config", r#"{"hold_ms": 300}"#])).unwrap();
        assert_eq!(timing.hold_timeout, Duration::from_millis(300));
        assert_eq!(timing.conn_idle, Timing::default().conn_idle);
        assert_eq!(timing.idle_exit, Timing::default().idle_exit);
        assert_eq!(
            Timing::default().hold_timeout,
            nika_host::DEFAULT_HOLD_TIMEOUT
        );
    }

    #[test]
    fn neg_test_config_hold_ms_that_is_not_a_whole_number_of_ms_is_refused() {
        for json in [
            r#"{"hold_ms": -1}"#,
            r#"{"hold_ms": 1.5}"#,
            r#"{"hold_ms": "300"}"#,
            r#"{"hold_ms": null, "hold_s": 1}"#,
        ] {
            assert_eq!(parse(&words(&["--test-config", json])), None, "{json}");
        }
    }

    #[test]
    fn pos_a_key_left_out_keeps_the_hosts_own_value() {
        let timing = parse(&words(&["--test-config", r#"{"idle_ms": 200}"#])).unwrap();
        assert_eq!(timing.idle_exit, Duration::from_millis(200));
        assert_eq!(
            timing.inode_check_every,
            Timing::default().inode_check_every
        );
        assert_eq!(timing.proto, PROTO);
        assert_eq!(
            parse(&words(&["--test-config", "{}"])),
            Some(Timing::default())
        );
    }

    #[test]
    fn pos_test_config_app_exe_is_used() {
        let json = r#"{"app_exe": "/opt/nika/nika-app"}"#;
        let timing = parse(&words(&["--test-config", json])).unwrap();
        assert_eq!(timing.app_exe, Some(PathBuf::from("/opt/nika/nika-app")));
    }

    #[test]
    fn neg_test_config_app_exe_that_is_not_a_string_is_refused() {
        for json in [
            r#"{"app_exe": 1}"#,
            r#"{"app_exe": true}"#,
            r#"{"app_exe": ["/opt/nika/nika-app"]}"#,
            r#"{"app_exe": {}}"#,
        ] {
            assert_eq!(parse(&words(&["--test-config", json])), None, "{json}");
        }
    }

    #[test]
    fn neg_anything_but_the_flag_and_a_known_object_is_refused() {
        for args in [
            &["--test-config"][..],
            &["--test-config", "{}", "x"],
            &["--other", "{}"],
            &["--test-config", "{"],
            &["--test-config", "[]"],
            &["--test-config", r#"{"unknown": 1}"#],
            &["--test-config", r#"{"idle_ms": -1}"#],
        ] {
            assert_eq!(parse(&words(args)), None, "{args:?}");
        }
    }
}
