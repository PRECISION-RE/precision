use precision_binary_model::{BitCount, X86Register};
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
#[serde(rename(serialize = "RegisterSlice"), deny_unknown_fields)]
#[wire(view = RegisterSliceFieldsView)]
#[wire_source(error = RegisterSliceFieldsSourceError, constructed, buffered_error = RegisterSliceFieldsBufferedSourceError)]
pub struct RegisterSliceFields {
    pub register: X86Register,
    pub offset: BitCount,
    pub size: BitCount,
}
