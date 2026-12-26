//! What the tests of the features over `config.json` share: a config folder of their own and the
//! call of one op of a table. It names no feature: a test gives the sections of its store.

use std::fs;
use std::sync::Arc;

use nika_kernel::error::ErrorCode;
use nika_kernel::ops::OpName;
use nika_kernel::proto::Request;
use nika_platform::paths::Paths;
use nika_platform::private_fs::{ensure_private_dir, write_private_atomic};
use nika_platform::testing::TempDir;
use nika_platform::user::current_owner;
use serde_json::Value;

use crate::shared::clock::Clock;
use crate::shared::config_doc::{ConfigStore, Section};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, RequestCtx};

/// The folders of nika in a temp folder, the config folder private and empty.
pub(crate) struct ConfigDir {
    /// Holds the folder of `paths` for as long as the test runs.
    pub(crate) tmp: TempDir,
    pub(crate) paths: Paths,
}

impl ConfigDir {
    pub(crate) fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let state = tmp.path().join("s");
        let paths = Paths {
            config: tmp.path().join("c"),
            run: state.join("run"),
            state,
        };
        ensure_private_dir(&paths.config, &current_owner().unwrap()).unwrap();
        Self { tmp, paths }
    }

    pub(crate) fn store(
        &self,
        sections: Vec<Arc<dyn Section>>,
        clock: Arc<dyn Clock>,
    ) -> ConfigStore {
        let owner = current_owner().unwrap();
        ConfigStore::new(&self.paths, owner, sections, clock, Arc::new(|_, _| {}))
    }

    pub(crate) fn write_config(&self, content: &[u8]) {
        let owner = current_owner().unwrap();
        write_private_atomic(&self.paths.config, "config.json", content, &owner).unwrap();
    }

    /// The file as it is, `None` when there is none.
    pub(crate) fn config(&self) -> Option<Vec<u8>> {
        fs::read(self.paths.config_file()).ok()
    }

    pub(crate) fn doc(&self) -> Value {
        serde_json::from_slice(&self.config().unwrap()).unwrap()
    }
}

/// Runs `op` with `args` as the pipeline does: its argument check, then its handler.
pub(crate) fn run(table: &OpTable, op: OpName, args: Value) -> Result<Value, ErrorCode> {
    let entry = table.get(op).unwrap();
    (entry.check)(&args).map_err(|e| e.code)?;
    let mut ctx = RequestCtx::new(ConnInfo::test());
    ctx.req = Some(Request {
        v: 1,
        id: 1,
        op: op.as_str().to_owned(),
        args,
    });
    (entry.run)(&ctx).map_err(|e| e.code)
}
