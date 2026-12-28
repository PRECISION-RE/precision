use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::assessed_group::AssessedGroup;
use super::checked_name_claims::CheckedNameClaims;
use super::checked_value_contest::CheckedValueContest;
#[cfg(test)]
use super::conflict::Conflict;
#[cfg(test)]
use super::name_support::NameSupport;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_fact_conflict::ScopedFactConflict;
use super::scoped_name_supports::ScopedNameSupports;
use crate::{ClaimId, SymbolName};

/// Primary names, aliases and conflicts under their original admission.
pub(super) struct ScopedNameResolution<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
{
    contest: CheckedValueContest<'claims, 'memory, 'resources, A, SymbolName>,
    primary: ScopedNameSupports<'memory, 'resources, A>,
    aliases: ScopedNameSupports<'memory, 'resources, A>,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "gap: no production path reads the conflicts of the checked resolution yet; the parity tests do"
        )
    )]
    conflict: ScopedFactConflict<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedNameResolution<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedNameResolution")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedNameResolution<'_, '_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        let primary = match self.primary.supports() {
            [] => super::primary_name_projection::PrimaryNameProjection::Absent,
            [name] => super::primary_name_projection::PrimaryNameProjection::Resolved(name),
            _ => super::primary_name_projection::PrimaryNameProjection::Unresolved(
                self.primary.wire_supports(),
            ),
        };
        let projection = super::effective_value_projection::EffectiveValueProjection::Name {
            primary: &primary,
            aliases: self.aliases.wire_supports(),
        };
        precision_wire_model::WireValue::visit_root(&projection, visitor)
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedNameResolution<'claims, 'memory, 'resources, A>
{
    /// Resolves names without detaching their admitted text and evidence.
    #[expect(
        clippy::indexing_slicing,
        reason = "the contenders are positions of the proposals"
    )]
    pub(super) fn resolve<E>(
        group: &AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let names = CheckedNameClaims::collect(group, checkpoint)?;
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = group.memory;
        let frame_bytes = size_of::<Self>()
            - size_of::<CheckedValueContest<'claims, 'memory, 'resources, A, SymbolName>>()
            - size_of::<[ScopedNameSupports<'memory, 'resources, A>; 2]>()
            - size_of::<ScopedFactConflict<'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let CheckedNameClaims {
            primary,
            aliases,
            _reservation: alias_reservation,
            _frame: alias_frame,
        } = names;
        let contest = primary.contest(
            &mut |left, right, checkpoint| left.compare_checked(right, checkpoint),
            checkpoint,
        )?;
        let scratch_frame = memory
            .reserve(
                (size_of::<Vec<(&SymbolName, ClaimId)>>()
                    + size_of::<[MemoryReservation<'_, '_, A>; 2]>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let bytes = memory
            .checked_product(
                contest.contenders.len() as u64,
                size_of::<(&SymbolName, ClaimId)>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut pairs = Vec::new();
        pairs
            .try_reserve_exact(contest.contenders.len())
            .map_err(ResolutionAdmissionError::Allocation)?;
        for &index in &contest.contenders {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            let proposal = &contest.claims.proposals[index];
            pairs.push((proposal.value, proposal.claim));
        }
        let primary = ScopedNameSupports::collect(&pairs, None, memory, checkpoint)?;
        let excluded = if let [only] = primary.supports() {
            Some(only.name())
        } else {
            None
        };
        let resolved_aliases = ScopedNameSupports::collect(&aliases, excluded, memory, checkpoint)?;
        let conflict = ScopedFactConflict::from_contest(
            group.fact(),
            None,
            &contest,
            &mut |left, right, checkpoint| left.compare_checked(right, checkpoint),
            checkpoint,
        )?;
        drop(pairs);
        drop(scratch);
        drop(scratch_frame);
        drop(aliases);
        drop(alias_reservation);
        drop(alias_frame);
        Ok(Self {
            contest,
            primary,
            aliases: resolved_aliases,
            conflict,
            _frame: frame,
        })
    }

    /// Sorted contenders; zero, one or multiple names describe the primary state.
    #[cfg(test)]
    pub(super) fn primary(&self) -> &[NameSupport] {
        self.primary.supports()
    }

    /// Retained aliases in semantic order.
    #[cfg(test)]
    pub(super) fn aliases(&self) -> &[NameSupport] {
        self.aliases.supports()
    }

    /// Claim standings across primary and alias evidence.
    pub(super) fn standings(&self) -> &super::claim_standings::ClaimStandings {
        self.contest.standings()
    }

    /// Optional disagreement among primary name proposals.
    #[cfg(test)]
    pub(super) fn conflict(&self) -> Option<&Conflict> {
        self.conflict.conflict()
    }
}
