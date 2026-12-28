use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_data_type_support::ScopedDataTypeSupport;
use crate::{ClaimId, DataTypeAssertion, FactKey};

/// Effective definition property and its admitted support.
pub(in crate::arbitration) struct ScopedTypeProperty<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    fact: FactKey,
    support: ScopedDataTypeSupport<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedTypeProperty<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedTypeProperty")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedTypeProperty<'_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection = super::super::constraint::ResolvedPropertyProjection {
            fact: self.fact,
            support: &self.support,
        };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedTypeProperty<'memory, 'resources, A>
{
    /// Copies an effective fixed property and its ordered original support.
    pub(in crate::arbitration) fn copy<E>(
        fact: FactKey,
        assertion: &DataTypeAssertion,
        claims: &[ClaimId],
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let bytes = size_of::<Self>() - size_of::<ScopedDataTypeSupport<'memory, 'resources, A>>();
        let frame = memory
            .reserve(bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let support = ScopedDataTypeSupport::copy(
            assertion,
            claims.len(),
            claims.iter().copied(),
            memory,
            checkpoint,
        )?;
        Ok(Self {
            fact,
            support,
            _frame: frame,
        })
    }

    #[cfg(test)]
    pub(in crate::arbitration) fn fact(&self) -> FactKey {
        self.fact
    }
    pub(in crate::arbitration) fn support(&self) -> &ScopedDataTypeSupport<'memory, 'resources, A> {
        &self.support
    }
}
