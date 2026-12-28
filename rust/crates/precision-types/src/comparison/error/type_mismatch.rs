use crate::{TypeId, TypeShape};
use precision_binary_model::BitCount;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Proven difference between two independently resolved type definitions.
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
#[serde(tag = "mismatch", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = TypeMismatchView)]
pub enum TypeMismatch {
    /// Complete type widths differ.
    #[error("type {left} and type {right} have different complete widths")]
    Width {
        /// First definition identity.
        left: TypeId,
        /// Second definition identity.
        right: TypeId,
        /// First complete width.
        left_bits: BitCount,
        /// Second complete width.
        right_bits: BitCount,
    },
    /// Fully known semantic shape properties differ.
    #[error("type {left} and type {right} have incompatible semantic shapes")]
    Shape {
        /// First definition identity.
        left: TypeId,
        /// Second definition identity.
        right: TypeId,
        /// First resolved shape.
        left_shape: TypeShape,
        /// Second resolved shape.
        right_shape: TypeShape,
    },
}
