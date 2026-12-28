use crate::TypeId;
use precision_binary_model::BitCount;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Proven exclusion of a semantic integer from its declared primitive range.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Error,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(tag = "range", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = IntegerRangeViolationView)]
pub enum IntegerRangeViolation {
    /// Value lies outside a signed two's-complement range.
    #[error("integer is outside the signed range of type {type_id}")]
    Signed {
        /// Primitive definition establishing the range.
        type_id: TypeId,
        /// Declared storage width.
        bits: BitCount,
    },
    /// Value is negative or exceeds an unsigned range.
    #[error("integer is outside the unsigned range of type {type_id}")]
    Unsigned {
        /// Primitive definition establishing the range.
        type_id: TypeId,
        /// Declared storage width.
        bits: BitCount,
    },
    /// Boolean semantic values are zero and one.
    #[error("integer is outside the Boolean range of type {type_id}")]
    Boolean {
        /// Primitive definition establishing the range.
        type_id: TypeId,
    },
}
