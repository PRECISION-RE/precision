use super::IntegerRangeViolation;
use crate::{ScopedIntegerValue, TypeId};

/// Integer range result and its original value and definition grants.
#[derive(Debug)]
pub struct ScopedIntegerTypeCheck<G> {
    pub(super) value: ScopedIntegerValue<G>,
    pub(super) declared_type: TypeId,
    pub(super) violation: Option<IntegerRangeViolation>,
    pub(super) definitions: Vec<TypeId>,
    pub(super) _backing: Option<G>,
    pub(super) _frame: G,
}

impl<G> ScopedIntegerTypeCheck<G> {
    fn projection(&self) -> super::integer_type_check_projection::IntegerTypeCheckProjection<'_> {
        super::integer_type_check_projection::IntegerTypeCheckProjection {
            value: self.value.value(),
            declared_type: self.declared_type,
            violation: self.violation.as_ref(),
            definitions: &self.definitions,
        }
    }

    /// Compares retained range witnesses under the original checkpoint.
    ///
    /// # Errors
    /// The original checkpoint refusal.
    pub fn compare_checked<E, H>(
        &self,
        other: &ScopedIntegerTypeCheck<H>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, E> {
        self.projection()
            .compare_checked(&other.projection(), checkpoint)
    }

    /// Borrows the immutable wire representation while all original grants remain live.
    #[must_use]
    pub fn wire_view(&self) -> impl precision_wire_model::WireValue + '_ {
        self.projection()
    }
    /// Exact integer while its original grants remain live.
    #[must_use]
    pub const fn value(&self) -> &crate::IntegerValue {
        self.value.value()
    }

    /// Declared type before transparent traversal.
    #[must_use]
    pub const fn declared_type(&self) -> TypeId {
        self.declared_type
    }

    /// Proven range violation, when present.
    #[must_use]
    pub const fn violation(&self) -> Option<&IntegerRangeViolation> {
        self.violation.as_ref()
    }

    /// Consulted definition identities in stable order.
    #[must_use]
    pub fn definitions(&self) -> &[TypeId] {
        &self.definitions
    }
}
