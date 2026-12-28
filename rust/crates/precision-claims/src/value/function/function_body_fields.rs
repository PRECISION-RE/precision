use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel)]
#[serde(rename(serialize = "FunctionBody"), deny_unknown_fields)]
#[wire(view = FunctionBodyFieldsView)]
pub(super) struct FunctionBodyFields<R> {
    pub(super) ranges: R,
}
