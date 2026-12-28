use precision_binary_model::BitCount;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[derive(
    Debug,
    Clone,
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
#[serde(rename(serialize = "ValueStorage"), deny_unknown_fields)]
#[wire(view = ValueStorageFieldsView)]
#[wire_source(error = ValueStorageFieldsSourceError, constructed, borrowed, buffered_error = ValueStorageFieldsBufferedSourceError)]
pub struct ValueStorageFields<P> {
    pub(super) size: BitCount,
    pub(super) pieces: P,
}
