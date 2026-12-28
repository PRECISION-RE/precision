use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::fixed_scalar::FixedScalar;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_support_claims::ScopedSupportClaims;
use crate::ClaimId;

/// Fixed assertion and support identities under the original workspace.
pub(super) struct ScopedFixedSupport<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T: FixedScalar,
> {
    value: T,
    claims: ScopedSupportClaims<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized, T: FixedScalar> std::fmt::Debug
    for ScopedFixedSupport<'_, '_, A, T>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedFixedSupport")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized, T: FixedScalar + precision_wire_model::WireValue>
    precision_wire_model::WireValue for ScopedFixedSupport<'_, '_, A, T>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection = super::value_support_projection::ValueSupportProjection {
            value: &self.value,
            claims: self.claims.wire_claims(),
        };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized, T: FixedScalar>
    ScopedFixedSupport<'memory, 'resources, A, T>
{
    /// Copies fixed fields and counted identities while retaining the original account.
    pub(super) fn copy<E>(
        value: T,
        count: usize,
        identities: impl IntoIterator<Item = ClaimId>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let bytes = size_of::<Self>() - size_of::<ScopedSupportClaims<'memory, 'resources, A>>();
        let frame = memory
            .reserve(bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let claims = ScopedSupportClaims::copy(count, identities, memory, checkpoint)?;
        Ok(Self {
            value,
            claims,
            _frame: frame,
        })
    }

    pub(super) fn value(&self) -> &T {
        &self.value
    }
    pub(super) fn claims(&self) -> &[ClaimId] {
        self.claims.claims()
    }
}
