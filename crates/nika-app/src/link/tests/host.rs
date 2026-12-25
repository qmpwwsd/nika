//! A real host for the cases that need one, as a program of its own: a host refuses a client of
//! its own process, and hardens the process it runs in. The test starts its own binary again for
//! the helper below, which runs the host.

use std::io::Read as _;
use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nika_platform::channel::{Conn, ConnectError, FakeServerCheck, connect_checked};
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;

use super::super::road::{Road, RoadError};
use super::peer::{DEADLINE, lock};

#[path = "../../../tests/support/host.rs"]
mod support;

/// Names the temp folder of the helper. Without it the helper does nothing, so that
/// `cargo test -- --ignored` starts no host.
const ROOT_VAR: &str = "NIKA_TEST_LINK_HOST_ROOT";

/// Starts the name of the host's pipe on Windows.
const PIPE: &str = "nika-test-link-host";

#[test]
#[ignore = "helper process: the host of the link tests, which start it"]
fn helper_is_a_host() {
    let Some(root) = std::env::var_os(ROOT_VAR).map(PathBuf::from) else {
        return;
    };
    let config = support::config(&root, PIPE).unwrap();
    // It looks for no other host: its folder is new.
    let none = FakeServerCheck {
        allowed: Vec::new(),
    };
    nika_host::run(config, Box::new(none)).unwrap();
}

/// A road that starts the helper when it may start a host. The child ends with the road.
pub(super) struct HostRoad {
    temp: TempDir,
    child: Mutex<Option<Child>>,
}

impl HostRoad {
    pub(super) fn new() -> Arc<Self> {
        let temp = TempDir::new().unwrap();
        for folder in ["h", "t"] {
            std::fs::create_dir(temp.path().join(folder)).unwrap();
        }
        Arc::new(Self {
            temp,
            child: Mutex::default(),
        })
    }

    fn spawn(&self) -> Child {
        let helper = "link::tests::host::helper_is_a_host";
        let mut command = support::command(self.temp.path(), helper, ROOT_VAR).unwrap();
        command.spawn().unwrap()
    }
}

impl Road for Arc<HostRoad> {
    fn connect(&self, start: bool) -> Result<Conn, RoadError> {
        let mut child = lock(&self.child);
        if start && child.is_none() {
            *child = Some(self.spawn());
        }
        let Some(host) = child.as_mut() else {
            return Err(RoadError::Connect(ConnectError::NotRunning));
        };
        // The real check would refuse this host: it runs the test binary, not `nika`.
        let check = FakeServerCheck {
            allowed: vec![host.id()],
        };
        let me = current_owner().unwrap();
        let waited = Instant::now();
        loop {
            match connect_checked(&support::endpoint(self.temp.path(), PIPE), &me, &check) {
                Err(ConnectError::NotRunning) if start => {}
                done => return done.map_err(RoadError::Connect),
            }
            if let Some(status) = host.try_wait().unwrap() {
                let mut said = String::new();
                if let Some(stderr) = host.stderr.as_mut() {
                    let _ = stderr.read_to_string(&mut said);
                }
                panic!("the host ended: {status}: {said}");
            }
            assert!(waited.elapsed() < DEADLINE, "waited in vain for the host");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for HostRoad {
    fn drop(&mut self) {
        if let Some(mut child) = lock(&self.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
