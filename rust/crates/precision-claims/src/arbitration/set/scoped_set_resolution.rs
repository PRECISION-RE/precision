use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_group::AssessedGroup;
use super::super::checked_entry_count::checked_increment;
use super::super::checked_value_claims::CheckedValueClaims;
use super::super::claim_standing::ClaimStanding;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_claim_standings::ScopedClaimStandings;
use super::{ScopedSetMember, ScopedSetMembers};
use crate::value::{MembershipEvidence, SetExtent};
use crate::{ClaimId, ConflictMember};

/// Complete scoped set membership and per-claim standings.
pub(in crate::arbitration) struct ScopedSetResolution<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T,
    S,
> {
    _claims: CheckedValueClaims<'claims, 'memory, 'resources, A, S>,
    members: Vec<ScopedSetMember<'claims, 'memory, 'resources, A, T>>,
    standings: ScopedClaimStandings<'memory, 'resources, A>,
    closed_by: Vec<ClaimId>,
    _reservation: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T: Copy + Ord,
    S: MembershipEvidence<T>,
> ScopedSetResolution<'claims, 'memory, 'resources, A, T, S>
{
    /// Resolves every member and aggregates assertion standings under one account.
    pub(in crate::arbitration) fn resolve<E>(
        group: &AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
        claims: CheckedValueClaims<'claims, 'memory, 'resources, A, S>,
        member_scope: impl Fn(&T) -> Option<ConflictMember>,
        scoped_member: impl Fn(ConflictMember) -> Option<T>,
        witnessed: &mut impl FnMut(
            &T,
            &CheckedValueClaims<'claims, 'memory, 'resources, A, S>,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<bool, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = group.memory;
        let frame_bytes = size_of::<Self>()
            - size_of::<CheckedValueClaims<'claims, 'memory, 'resources, A, S>>()
            - size_of::<ScopedClaimStandings<'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let source =
            ScopedSetMembers::collect(group, &claims, &member_scope, &scoped_member, checkpoint)?;
        let bytes = memory
            .checked_product(
                source.members().len() as u64,
                size_of::<ScopedSetMember<'claims, 'memory, 'resources, A, T>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut members = Vec::new();
        members
            .try_reserve_exact(source.members().len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        for member in source.members() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let has_witness = witnessed(member, &claims, checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let mut resolved = ScopedSetMember::resolve(
                group,
                &claims,
                *member,
                member_scope(member),
                has_witness,
                checkpoint,
            )?;
            resolved.retire_inline_frames();
            members.push(resolved);
        }
        drop(source);
        let mut capacity = claims.standings().len();
        for _ in claims.proposals() {
            capacity = checked_increment(capacity, memory)?;
        }
        let mut standings = ScopedClaimStandings::new(capacity, memory, checkpoint)?;
        for (identity, standing) in claims.standings().iter() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            standings = standings.insert(*identity, *standing, checkpoint)?;
        }
        let mut closed_count = 0;
        for proposal in claims.proposals() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let standing = Self::contribution(proposal.claim, &members, checkpoint)?;
            standings = standings.insert(proposal.claim, standing, checkpoint)?;
            if proposal.value.extent() == SetExtent::Closed
                && standing == ClaimStanding::Effective
                && group
                    .member_scope(proposal.claim, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
                    .is_none()
            {
                closed_count = checked_increment(closed_count, memory)?;
            }
        }
        let bytes = memory
            .checked_product(closed_count as u64, size_of::<ClaimId>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        reservation
            .grow(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut closed_by = Vec::new();
        closed_by
            .try_reserve_exact(closed_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        for proposal in claims.proposals() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if proposal.value.extent() == SetExtent::Closed
                && Self::contribution(proposal.claim, &members, checkpoint)?
                    == ClaimStanding::Effective
                && group
                    .member_scope(proposal.claim, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
                    .is_none()
            {
                closed_by.push(proposal.claim);
            }
        }
        Ok(Self {
            _claims: claims,
            members,
            standings,
            closed_by,
            _reservation: reservation,
            _frame: frame,
        })
    }

    fn contribution<E: std::error::Error + 'static>(
        identity: ClaimId,
        members: &[ScopedSetMember<'claims, 'memory, 'resources, A, T>],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<ClaimStanding, ResolutionAdmissionError<E>> {
        let mut effective = false;
        let mut tied = false;
        let mut other = false;
        for member in members {
            for (claim, standing) in member.scalar().contest().standings().iter() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if *claim == identity {
                    match standing {
                        ClaimStanding::Effective => effective = true,
                        ClaimStanding::Tied => {
                            tied = true;
                            other = true;
                        }
                        _ => other = true,
                    }
                    break;
                }
            }
        }
        Ok(if !other {
            ClaimStanding::Effective
        } else if effective {
            ClaimStanding::PartiallyEffective
        } else if tied {
            ClaimStanding::Tied
        } else {
            ClaimStanding::Overruled
        })
    }

    /// Ordered membership outcomes and their still-live original evidence.
    #[cfg(test)]
    pub(in crate::arbitration) fn members(
        &self,
    ) -> &[ScopedSetMember<'claims, 'memory, 'resources, A, T>] {
        &self.members
    }

    /// Claim standings across all memberships.
    pub(in crate::arbitration) fn standings(
        &self,
    ) -> &super::super::claim_standings::ClaimStandings {
        self.standings.standings()
    }

    /// Claims that certify complete effective membership.
    #[cfg(test)]
    pub(in crate::arbitration) fn closed_by(&self) -> &[ClaimId] {
        &self.closed_by
    }

    /// Borrowed set contents while all original reservations remain live.
    pub(in crate::arbitration) fn wire_value(&self) -> impl precision_wire_model::WireValue + '_
    where
        T: precision_wire_model::WireValue,
    {
        super::set_value_projection::SetValueProjection {
            entries: &self.members,
            closed_by: &self.closed_by,
        }
    }
}
