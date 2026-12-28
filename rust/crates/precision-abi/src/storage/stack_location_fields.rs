use precision_binary_model::{BitCount, ByteDisplacement};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(rename(serialize = "StackLocation"), deny_unknown_fields)]
#[wire(view = StackLocationFieldsView)]
#[wire_source(error = StackLocationFieldsSourceError, constructed, buffered_error = StackLocationFieldsBufferedSourceError)]
pub struct StackLocationFields {
    pub offset: ByteDisplacement,
    pub size: BitCount,
}
