use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::checked_value_contest::CheckedValueContest;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_data_type_assertion::ScopedDataTypeAssertion;
use super::scoped_support_claims::ScopedSupportClaims;
use crate::value::DataTypeAssertionBorrowed;
use crate::{ClaimId, DataTypeAssertion};

/// A data assertion and its support under their original live account.
pub(super) struct ScopedDataTypeSupport<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    assertion: ScopedDataTypeAssertion<'memory, 'resources, A>,
    claims: ScopedSupportClaims<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedDataTypeSupport<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedDataTypeSupport")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedDataTypeSupport<'_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection = super::value_support_projection::ValueSupportProjection {
            value: &self.assertion,
            claims: self.claims.wire_claims(),
        };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedDataTypeSupport<'memory, 'resources, A>
{
    /// Copies one complete contender group under its original account.
    #[expect(
        clippy::indexing_slicing,
        reason = "the contenders are positions of the proposals"
    )]
    pub(super) fn from_contenders<E>(
        contest: &CheckedValueContest<'_, 'memory, 'resources, A, DataTypeAssertion>,
        contenders: &[usize],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let first = contenders
            .first()
            .ok_or(ResolutionAdmissionError::EmptyDataTypeContender)?;
        Self::copy(
            contest.claims.proposals[*first].value,
            contenders.len(),
            contenders
                .iter()
                .map(|&index| contest.claims.proposals[index].claim),
            contest.claims.memory,
            checkpoint,
        )
    }

    /// Copies an assertion and its counted ordered support identities.
    pub(super) fn copy<E>(
        source: &DataTypeAssertion,
        count: usize,
        identities: impl IntoIterator<Item = ClaimId>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        Self::copy_borrowed(source.into(), count, identities, memory, checkpoint)
    }

    /// Copies borrowed fields and their counted original support identities.
    pub(super) fn copy_borrowed<E>(
        source: DataTypeAssertionBorrowed<'_>,
        count: usize,
        identities: impl IntoIterator<Item = ClaimId>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame_bytes = size_of::<Self>()
            - size_of::<ScopedDataTypeAssertion<'memory, 'resources, A>>()
            - size_of::<ScopedSupportClaims<'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let claims = ScopedSupportClaims::copy(count, identities, memory, checkpoint)?;
        let assertion = ScopedDataTypeAssertion::copy_borrowed(source, memory, checkpoint)?;
        Ok(Self {
            assertion,
            claims,
            _frame: frame,
        })
    }

    pub(super) fn assertion(&self) -> &ScopedDataTypeAssertion<'memory, 'resources, A> {
        &self.assertion
    }
    pub(super) fn claims(&self) -> &[ClaimId] {
        self.claims.claims()
    }
}
