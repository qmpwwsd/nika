//! `no_host`: only an endpoint where nothing listens is "no host".

#[cfg(unix)]
use nika_platform::channel::{Conn, Endpoint, FakeServerCheck, connect_checked};
#[cfg(unix)]
use nika_platform::testing::TempDir;
#[cfg(unix)]
use nika_platform::user::current_owner;

use super::super::HostLink as _;
#[cfg(unix)]
use super::super::road::{Road, RoadError};
use super::Rig;
use super::peer::{Peer, PeerRoad, well};

/// A road to whatever is, or is not, at `0`.
#[cfg(unix)]
struct At(std::path::PathBuf);

#[cfg(unix)]
impl Road for At {
    fn connect(&self, _start: bool) -> Result<Conn, RoadError> {
        let me = current_owner().unwrap();
        let check = FakeServerCheck {
            allowed: vec![std::process::id()],
        };
        connect_checked(&Endpoint::Unix(self.0.clone()), &me, &check).map_err(RoadError::Connect)
    }
}

#[cfg(unix)]
#[test]
fn pos_no_socket_is_no_host() {
    let temp = TempDir::new().unwrap();
    let rig = Rig::new(At(temp.path().join("none.sock")));
    assert!(rig.link.no_host());
}

#[cfg(unix)]
#[test]
fn pos_a_socket_file_that_nobody_serves_is_no_host() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("dead.sock");
    drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
    assert!(path.exists());
    let rig = Rig::new(At(path));
    assert!(rig.link.no_host());
}

#[test]
fn neg_a_live_host_is_a_host() {
    let peer = Peer::start(well);
    let rig = Rig::new(PeerRoad::to(&peer));
    assert!(!rig.link.no_host());
}

#[test]
fn neg_something_that_is_not_nika_is_not_no_host() {
    let peer = Peer::start(well);
    let rig = Rig::new(PeerRoad::refusing(&peer));
    assert!(!rig.link.no_host());
}
