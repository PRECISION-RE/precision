use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::super::assessed_group::AssessedGroup;
use super::super::checked_entry_count::checked_increment;
use super::super::checked_value_claims::CheckedValueClaims;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use crate::ConflictMember;
use crate::value::MembershipEvidence;

/// Ordered members under the same account as their assessed source claims.
pub(in crate::arbitration) struct ScopedSetMembers<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
    T,
> {
    members: Vec<T>,
    reservation: MemoryReservation<'memory, 'resources, A>,
    memory: &'memory ScopedMemory<'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized, T: Copy + Ord>
    ScopedSetMembers<'memory, 'resources, A, T>
{
    /// Collects scoped decisions and explicit members in semantic order.
    pub(in crate::arbitration) fn collect<S, E>(
        group: &AssessedGroup<'_, '_, 'memory, 'resources, A>,
        claims: &CheckedValueClaims<'_, 'memory, 'resources, A, S>,
        member_scope: impl Fn(&T) -> Option<ConflictMember>,
        scoped_member: impl Fn(ConflictMember) -> Option<T>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        S: MembershipEvidence<T>,
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = group.memory;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut result = Self {
            members: Vec::new(),
            reservation: memory.empty_reservation(),
            memory,
            _frame: frame,
        };
        for proposal in claims.proposals() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let scope = group
                .member_scope(proposal.claim, checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?;
            if let Some(member) = scope.and_then(&scoped_member) {
                result.insert(member, checkpoint)?;
            }
            for (member, _) in proposal.value.explicit_memberships() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                if scope.is_none_or(|scope| Some(scope) == member_scope(member)) {
                    result.insert(*member, checkpoint)?;
                }
            }
        }
        Ok(result)
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "the position counts down from the number of members"
    )]
    fn insert<E>(
        &mut self,
        member: T,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<(), ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let mut position = self.members.len();
        while position > 0 {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            match self.members[position - 1].cmp(&member) {
                std::cmp::Ordering::Equal => return Ok(()),
                std::cmp::Ordering::Less => break,
                std::cmp::Ordering::Greater => position -= 1,
            }
        }
        if self.members.len() == self.members.capacity() {
            let count = checked_increment(self.members.len(), self.memory)?;
            let scratch = self
                .memory
                .reserve(
                    (size_of::<Vec<T>>() + size_of::<[MemoryReservation<'_, '_, A>; 2]>()) as u64,
                )
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let bytes = self
                .memory
                .checked_product(count as u64, size_of::<T>() as u64)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let reservation = self
                .memory
                .reserve(bytes)
                .map_err(E::from)
                .map_err(ResolutionAdmissionError::Stopped)?;
            let mut replacement = Vec::new();
            replacement
                .try_reserve_exact(count)
                .map_err(ResolutionAdmissionError::Allocation)?;
            for existing in &self.members {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                replacement.push(*existing);
            }
            self.members = replacement;
            self.reservation = reservation;
            drop(scratch);
        }
        self.members.push(member);
        for index in (position..self.members.len() - 1).rev() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            self.members.swap(index, index + 1);
        }
        Ok(())
    }

    /// Members in canonical semantic order.
    pub(in crate::arbitration) fn members(&self) -> &[T] {
        &self.members
    }
}

#[cfg(test)]
mod tests {
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds, ScopedMemory};

    use super::ScopedSetMembers;
    use crate::arbitration::resolution_admission_error::ResolutionAdmissionError;

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("checkpoint stopped")]
        Checkpoint,
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
    }

    #[test]
    fn insertion_preserves_order_and_stops_before_a_later_move() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let frame = memory
            .reserve(size_of::<ScopedSetMembers<'_, '_, ResourceBounds, u32>>() as u64)
            .unwrap();
        let mut members = ScopedSetMembers {
            members: Vec::new(),
            reservation: memory.empty_reservation(),
            memory: &memory,
            _frame: frame,
        };
        for member in [7_u32, 1, 4, 7] {
            members.insert(member, &mut || Ok::<_, Stop>(())).unwrap();
        }
        assert_eq!(members.members(), [1, 4, 7]);
        let stopped = members.insert(2, &mut || Err(Stop::Checkpoint));
        assert!(matches!(
            stopped,
            Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(members.members(), [1, 4, 7]);
    }
}
