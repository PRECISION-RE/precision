use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_group::AssessedGroup;
use super::super::checked_value_claims::CheckedValueClaims;
use super::super::claim_standing::ClaimStanding;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_claim_standings::ScopedClaimStandings;
use super::super::scoped_fact_conflict::ScopedFactConflict;
use super::super::scoped_fixed_scalar::ScopedFixedScalar;
use super::super::value_proposal::ValueProposal;
use crate::ConflictMember;
use crate::value::{Membership, MembershipEvidence};

/// One scoped membership contest and its original evidence.
pub(in crate::arbitration) struct ScopedSetMember<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T,
> {
    member: T,
    scalar: ScopedFixedScalar<'claims, 'memory, 'resources, A, Membership>,
    conflict: ScopedFactConflict<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized, T> std::fmt::Debug for ScopedSetMember<'_, '_, '_, A, T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedSetMember")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized, T: precision_wire_model::WireValue>
    precision_wire_model::WireValue for ScopedSetMember<'_, '_, '_, A, T>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let projection = super::set_member_projection::SetMemberProjection {
            member: &self.member,
            membership: self.scalar.value(),
        };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized, T: Copy + Ord>
    ScopedSetMember<'claims, 'memory, 'resources, A, T>
{
    /// Resolves the exact scoped membership with original causal suppression.
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub(in crate::arbitration) fn resolve<S, E>(
        group: &AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
        claims: &CheckedValueClaims<'claims, 'memory, 'resources, A, S>,
        member: T,
        scope: Option<ConflictMember>,
        witnessed: bool,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        S: MembershipEvidence<T>,
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = group.memory;
        let frame_bytes = size_of::<Self>()
            - size_of::<ScopedFixedScalar<'claims, 'memory, 'resources, A, Membership>>()
            - size_of::<ScopedFactConflict<'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let suppressed = group.suppressed(scope, checkpoint)?;
        let mut standings =
            ScopedClaimStandings::new(claims.proposals().len(), memory, checkpoint)?;
        let bytes = memory
            .checked_product(
                claims.proposals().len() as u64,
                size_of::<ValueProposal<'_, Membership>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let claim_frame_bytes = size_of::<
            CheckedValueClaims<'claims, 'memory, 'resources, A, Membership>,
        >() - size_of::<ScopedClaimStandings<'memory, 'resources, A>>();
        let claim_frame = memory
            .reserve(claim_frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut proposals = Vec::new();
        proposals
            .try_reserve_exact(claims.proposals().len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        for proposal in claims.proposals() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let proposal_scope = group
                .member_scope(proposal.claim, checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?;
            if proposal_scope.is_some_and(|proposal_scope| Some(proposal_scope) != scope) {
                continue;
            }
            let mut membership = None;
            for (candidate, value) in proposal.value.explicit_memberships() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if candidate == &member {
                    membership = Some(value);
                    break;
                }
            }
            if membership.is_none() {
                membership = proposal
                    .value
                    .implicit_membership_checked(
                        &member,
                        &mut |left, right, _| Ok(left.cmp(right)),
                        checkpoint,
                    )
                    .map_err(ResolutionAdmissionError::Stopped)?;
            }
            let Some(membership) = membership else {
                continue;
            };
            if suppressed
                .contains(proposal.claim, checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?
            {
                standings =
                    standings.insert(proposal.claim, ClaimStanding::Overruled, checkpoint)?;
                continue;
            }
            proposals.push(ValueProposal {
                claim: proposal.claim,
                rank: proposal.rank,
                evidence: proposal.evidence,
                value: match membership {
                    Membership::Included => &Membership::Included,
                    Membership::Excluded => &Membership::Excluded,
                },
            });
        }
        drop(suppressed);
        let member_claims = CheckedValueClaims {
            standings,
            proposals,
            memory,
            reservation,
            frame: claim_frame,
        };
        let contest = member_claims.refutable_contest(
            witnessed.then_some(&Membership::Included),
            &mut |left, right, _| Ok(left.cmp(right)),
            checkpoint,
        )?;
        let scalar = ScopedFixedScalar::from_contest(contest, checkpoint)?;
        let conflict = ScopedFactConflict::from_contest(
            group.fact(),
            scope,
            scalar.contest(),
            &mut |left, right, _| Ok(left.cmp(right)),
            checkpoint,
        )?;
        Ok(Self {
            member,
            scalar,
            conflict,
            frame,
        })
    }

    /// Member represented by this retained contest.
    #[cfg(test)]
    pub(in crate::arbitration) fn member(&self) -> T {
        self.member
    }

    /// Membership value and original standings.
    pub(in crate::arbitration) fn scalar(
        &self,
    ) -> &ScopedFixedScalar<'claims, 'memory, 'resources, A, Membership> {
        &self.scalar
    }

    /// Optional membership disagreement.
    #[cfg(test)]
    pub(in crate::arbitration) fn conflict(&self) -> Option<&super::super::conflict::Conflict> {
        self.conflict.conflict()
    }

    pub(super) fn retire_inline_frames(&mut self) {
        self.scalar.retire_inline_frames();
        self.conflict.retire_inline_frame();
        self.frame.release_all();
    }
}
