//! The way to the host: where it is, and who may answer there.

use std::path::Path;
use std::time::Duration;

use nika_platform::channel::{Conn, ConnectError};
use nika_platform::host_place::{HostPlace, PlaceError};
use nika_platform::procinfo::own_exe_realpath;

/// How long a host that was just started has to listen.
const START_WAIT: Duration = Duration::from_secs(5);

/// Why a road made no connection.
pub(crate) enum RoadError {
    Place(PlaceError),
    Connect(ConnectError),
}

impl RoadError {
    /// The page's word: never the system's text, and no path.
    pub(super) fn reason(&self) -> &'static str {
        match self {
            Self::Place(PlaceError::NoProgram) => "no-program",
            Self::Connect(ConnectError::NotRunning) => "not-running",
            Self::Connect(ConnectError::NotNika(_)) => "not-nika",
            Self::Place(_) | Self::Connect(_) => "setup",
        }
    }
}

/// The way to the host.
pub(crate) trait Road: Send + Sync {
    /// Connects and checks who serves, before a byte is sent. `start` also starts a host when
    /// none listens.
    fn connect(&self, start: bool) -> Result<Conn, RoadError>;
}

/// The host of the `nika` beside this program.
#[cfg_attr(
    feature = "test-fakes",
    allow(dead_code, reason = "only the app's own run names it")
)]
pub(crate) struct Beside;

impl Road for Beside {
    fn connect(&self, start: bool) -> Result<Conn, RoadError> {
        let own = own_exe_realpath()
            .map_err(|error| RoadError::Place(PlaceError::OwnPath(error.kind())))?;
        connect_beside(&own, start)
    }
}

/// [`Beside`] for the program at `own`. The place is made again at each try.
pub(super) fn connect_beside(own: &Path, start: bool) -> Result<Conn, RoadError> {
    let place = HostPlace::beside(own).map_err(RoadError::Place)?;
    let conn = if start {
        place.connect_or_start(START_WAIT)
    } else {
        place.connect()
    };
    conn.map_err(RoadError::Connect)
}
