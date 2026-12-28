use super::TypeMismatch;
use serde::{Deserialize, Serialize};

/// Conservative semantic relation; unknown never supplies an incompatibility proof.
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
    precision_wire_model_derive::WireModel,
)]
#[serde(tag = "relation", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = TypeRelationView)]
#[expect(
    clippy::large_enum_variant,
    reason = "a scoped comparison is admitted by its size, and a boxed mismatch would escape that charge"
)]
pub enum TypeRelation {
    /// Same identity or completely known compatible non-nominal shape.
    Compatible,
    /// Known semantic properties contradict.
    Incompatible {
        /// Exact resolved definitions and properties establishing the contradiction.
        mismatch: TypeMismatch,
    },
    /// Incomplete, nominal or cyclic information prevents a conclusion.
    Unknown,
}
