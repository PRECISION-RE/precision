use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel,
)]
#[serde(rename(serialize = "AddressRange"))]
#[wire(view = AddressRangeFieldsView)]
pub(super) struct AddressRangeFields<A> {
    pub(super) start: A,
    #[serde(with = "precision_decimal_integer::decimal_string")]
    pub(super) length: u64,
}
