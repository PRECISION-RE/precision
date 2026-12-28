use precision_resource_bounds::ResourceAdmission;

use super::super::assessed_claims::AssessedClaims;
use super::super::checked_entry_count::checked_increment;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use crate::{FactComponent, FactKey, FactKind};

/// Whether a fact is an independent width or, when requested, shape slot.
pub(super) fn is_type_property(fact: FactKey, include_shape: bool) -> bool {
    fact.kind() == FactKind::DataType
        && fact.element().type_id().is_some()
        && match fact.component() {
            Some(FactComponent::TypeSize {}) => true,
            Some(FactComponent::TypeShape {}) => include_shape,
            _ => false,
        }
}

/// Counts matching immutable groups under their original admission and checkpoint.
pub(super) fn count_type_properties<A, E>(
    assessed: &AssessedClaims<'_, '_, '_, A>,
    include_shape: bool,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<usize, ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    let mut count = 0;
    let mut cursor = 0;
    while let Some((fact, _group)) = assessed.next_group(&mut cursor, checkpoint)? {
        if is_type_property(fact, include_shape) {
            count = checked_increment(count, assessed.memory())?;
        }
    }
    Ok(count)
}
