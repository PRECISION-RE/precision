use super::super::SourceModel;
use crate::WireValue;

/// Stable projection of the model's actual declaration default.
///
/// This capability does not admit arbitrary implementations or allocate a complete model.
pub trait SourceDefault: SourceModel {
    /// Immutable default with the same typed spelling as owned construction.
    fn default_value() -> &'static dyn WireValue;
}
