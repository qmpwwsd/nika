//! The settings' ops on the wire: `settings.get` and `settings.set`. It checks each op's
//! arguments and maps the op to the use case that answers it.

use std::sync::Arc;

use nika_kernel::error::ErrorCode;
use nika_kernel::ops::OpName;
use serde::Deserialize;
use serde_json::{Map, Value, to_value};

use crate::features::settings::app::SettingsService;
use crate::shared::op_args::{NoArgs, args, parsed};
use crate::shared::optable::OpTable;
use crate::shared::pipeline::refusal;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetArgs {
    patch: Map<String, Value>,
}

/// Adds the settings' ops to `table`.
pub(crate) fn register(table: OpTable, settings: &Arc<SettingsService>) -> OpTable {
    let for_get = Arc::clone(settings);
    let for_set = Arc::clone(settings);
    table
        .with(
            OpName::SettingsGet,
            |args| parsed::<NoArgs>(args).map(drop),
            Box::new(move |_| to_value(for_get.get()).map_err(|_| refusal(ErrorCode::Internal))),
        )
        .with(
            OpName::SettingsSet,
            // The values of the patch are judged under the store's lock, not here.
            |args| parsed::<SetArgs>(args).map(drop),
            Box::new(move |ctx| {
                let view = for_set.set(&parsed::<SetArgs>(args(ctx)?)?.patch)?;
                to_value(view).map_err(|_| refusal(ErrorCode::Internal))
            }),
        )
}
