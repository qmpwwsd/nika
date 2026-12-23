//! `<state>/hidden.json`: read through the safe reader, written as a private file of nika's.

use std::io;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_platform::paths::Paths;
use nika_platform::private_fs::{FsError, ensure_private_dir};
use nika_platform::safe_read::read_bounded;
use nika_platform::user::Owner;

use crate::features::hidden::domain::store::FILE_MAX;
use crate::features::hidden::domain::{HiddenFile, Unread};
use crate::shared::own_file::write_own_file;
use crate::shared::pipeline::refusal;

/// The file in the state folder of `paths`, of the user `owner`.
pub(crate) struct HiddenStore {
    paths: Paths,
    owner: Owner,
}

impl HiddenStore {
    pub(crate) fn new(paths: &Paths, owner: Owner) -> Self {
        Self {
            paths: paths.clone(),
            owner,
        }
    }
}

impl HiddenFile for HiddenStore {
    fn load(&self) -> Result<Option<Vec<u8>>, Unread> {
        match read_bounded(&self.paths.hidden_file(), FILE_MAX, &self.owner) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(FsError::Io(io::ErrorKind::NotFound)) => Ok(None),
            Err(FsError::Io(_)) => Err(Unread),
            Err(_) => Ok(Some(Vec::new())),
        }
    }

    fn save(&self, bytes: &[u8]) -> Result<(), ErrorBody> {
        let state = &self.paths.state;
        let name = self.paths.hidden_file();
        let name = name.file_name().and_then(|name| name.to_str());
        ensure_private_dir(state, &self.owner)
            .and_then(|()| {
                let name = name.ok_or(FsError::BadName)?;
                write_own_file(state, name, bytes, &self.owner)
            })
            .map_err(|_| refusal(ErrorCode::Internal))
    }
}
