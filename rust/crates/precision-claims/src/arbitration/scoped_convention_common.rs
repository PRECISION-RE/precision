use precision_abi::ScopedValueStorage;
#[cfg(test)]
use precision_abi::ValueStorage;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::convention_support_claims::next_claim;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_convention_assertion::{copy_storage, storage_error};
use super::scoped_convention_scalar::ScopedConventionScalar;
use super::scoped_convention_scalar_value::ScopedConventionScalarValue;
use crate::ClaimId;

/// Common convention storage and support retained under the original account.
pub(super) struct ScopedConventionCommon<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    storage: ScopedValueStorage<MemoryReservation<'memory, 'resources, A>>,
    claims: Vec<ClaimId>,
    _claims: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedConventionCommon<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedConventionCommon")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedConventionCommon<'_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection = super::value_support_projection::ValueSupportProjection {
            value: self.storage.value(),
            claims: &self.claims,
        };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedConventionCommon<'memory, 'resources, A>
{
    /// Folds tied storage while retaining every predecessor until its successor is admitted.
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub(super) fn from_scalar<E>(
        scalar: &ScopedConventionScalar<'_, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Self>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let ScopedConventionScalarValue::Unresolved(supports) = scalar.value() else {
            return Ok(None);
        };
        let Some(first) = supports
            .first()
            .and_then(|support| support.assertion().borrowed().storage())
        else {
            return Ok(None);
        };
        let memory = scalar.contest().claims.memory;
        let mut storage = copy_storage(first, memory, checkpoint)?;
        for support in supports.iter().skip(1) {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let Some(next) = support.assertion().borrowed().storage() else {
                return Ok(None);
            };
            let successor = storage
                .value()
                .common_known_checked(
                    next,
                    &mut |count, size| {
                        let bytes = memory
                            .checked_product(count as u64, size as u64)
                            .map_err(E::from)?;
                        memory.reserve(bytes).map_err(E::from)
                    },
                    checkpoint,
                )
                .map_err(storage_error)?;
            let Some(successor) = successor else {
                return Ok(None);
            };
            storage = successor;
        }
        let frame = memory
            .reserve(
                (size_of::<Self>()
                    - size_of::<ScopedValueStorage<MemoryReservation<'memory, 'resources, A>>>())
                    as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let _cursor_frame = memory
            .reserve((size_of::<Vec<usize>>() + size_of::<Option<ClaimId>>()) as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let cursor_bytes = memory
            .checked_product(supports.len() as u64, size_of::<usize>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let _cursors = memory
            .reserve(cursor_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut cursors = Vec::new();
        cursors
            .try_reserve_exact(supports.len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        for _ in supports {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            cursors.push(0);
        }
        let mut count = 0;
        while next_claim(supports, &[], &mut cursors, checkpoint)
            .map_err(ResolutionAdmissionError::Stopped)?
            .is_some()
        {
            count = super::checked_entry_count::checked_increment(count, memory)?;
        }
        for cursor in &mut cursors {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            *cursor = 0;
        }
        let bytes = memory
            .checked_product(count as u64, size_of::<ClaimId>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let claims_guard = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut claims = Vec::new();
        claims
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        while let Some(claim) = next_claim(supports, &[], &mut cursors, checkpoint)
            .map_err(ResolutionAdmissionError::Stopped)?
        {
            if claims.len() == count {
                let actual = super::checked_entry_count::checked_increment(count, memory)?;
                return Err(ResolutionAdmissionError::ConventionSupportReplay {
                    expected: count,
                    actual,
                });
            }
            claims.push(claim);
        }
        if claims.len() != count {
            return Err(ResolutionAdmissionError::ConventionSupportReplay {
                expected: count,
                actual: claims.len(),
            });
        }
        Ok(Some(Self {
            storage,
            claims,
            _claims: claims_guard,
            _frame: frame,
        }))
    }

    #[cfg(test)]
    pub(super) fn storage(&self) -> &ValueStorage {
        self.storage.value()
    }

    #[cfg(test)]
    pub(super) fn claims(&self) -> &[ClaimId] {
        &self.claims
    }
}
