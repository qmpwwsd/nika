//! The real screen model for the tests of `app`, which may not name `infra`.

use crate::features::sessions::{ScreenModel, Screens, VtScreens};

/// A new screen over `nika-screen`, of the default size.
pub(crate) fn vt_screen() -> Box<dyn ScreenModel> {
    VtScreens.open()
}
