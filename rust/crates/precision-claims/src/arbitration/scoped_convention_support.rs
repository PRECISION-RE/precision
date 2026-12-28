use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::checked_value_contest::CheckedValueContest;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_convention_assertion::ScopedConventionAssertion;
use super::scoped_support_claims::ScopedSupportClaims;
use crate::value::ConventionAssertionBorrowed;
use crate::{ClaimId, ConventionAssertion};

/// An assertion and its supporting claims under their original live account.
pub(super) struct ScopedConventionSupport<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    assertion: ScopedConventionAssertion<'memory, 'resources, A>,
    claims: ScopedSupportClaims<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedConventionSupport<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedConventionSupport")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedConventionSupport<'_, '_, A>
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
    ScopedConventionSupport<'memory, 'resources, A>
{
    /// Copies one ordered contender group without detaching any backing guard.
    #[expect(
        clippy::indexing_slicing,
        reason = "the contenders are positions of the proposals"
    )]
    pub(super) fn from_contenders<E>(
        contest: &CheckedValueContest<'_, 'memory, 'resources, A, ConventionAssertion>,
        contenders: &[usize],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let first = contenders
            .first()
            .ok_or(ResolutionAdmissionError::EmptyConventionContender)?;
        Self::copy(
            ConventionAssertionBorrowed::from(contest.claims.proposals[*first].value),
            contenders.len(),
            contenders
                .iter()
                .map(|&index| contest.claims.proposals[index].claim),
            contest.claims.memory,
            checkpoint,
        )
    }

    /// Copies one assertion and its already ordered supporting identities.
    pub(super) fn copy<E>(
        source: ConventionAssertionBorrowed<'_>,
        count: usize,
        identities: impl IntoIterator<Item = ClaimId>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame = memory
            .reserve(
                (size_of::<Self>()
                    - size_of::<ScopedConventionAssertion<'memory, 'resources, A>>()
                    - size_of::<ScopedSupportClaims<'memory, 'resources, A>>())
                    as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let claims = ScopedSupportClaims::copy(count, identities, memory, checkpoint)?;
        let assertion = ScopedConventionAssertion::copy(source, memory, checkpoint)?;
        Ok(Self {
            assertion,
            claims,
            _frame: frame,
        })
    }

    pub(super) fn assertion(&self) -> &ScopedConventionAssertion<'memory, 'resources, A> {
        &self.assertion
    }

    pub(super) fn claims(&self) -> &[ClaimId] {
        self.claims.claims()
    }
}
