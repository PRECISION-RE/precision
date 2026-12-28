use precision_binary_model::{ByteCount, StageRange};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::SwitchEntryEncoding;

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
#[serde(rename(serialize = "SwitchLayout"), deny_unknown_fields)]
#[wire(view = SwitchLayoutFieldsView)]
#[wire_source(error = SwitchLayoutFieldsSourceError, constructed, buffered_error = SwitchLayoutFieldsBufferedSourceError)]
pub struct SwitchLayoutFields {
    pub storage: StageRange,
    pub entry_size: ByteCount,
    pub encoding: SwitchEntryEncoding,
}
