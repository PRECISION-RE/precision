use std::cmp::Ordering;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::assessed_claim::Assessment;
use super::assessed_group::AssessedGroup;
use super::checked_entry_count::checked_increment;
use super::checked_value_claims::CheckedValueClaims;
use super::claim_standing::ClaimStanding;
use super::resolution_admission_error::ResolutionAdmissionError;
use crate::{ClaimId, FactValue, NameRole, SymbolName};

/// Primary proposals and ordered alias evidence under one original account.
pub(super) struct CheckedNameClaims<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    pub(super) primary: CheckedValueClaims<'claims, 'memory, 'resources, A, SymbolName>,
    pub(super) aliases: Vec<(&'claims SymbolName, ClaimId)>,
    pub(super) _reservation: MemoryReservation<'memory, 'resources, A>,
    pub(super) _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    CheckedNameClaims<'claims, 'memory, 'resources, A>
{
    /// Separates primary and alias evidence without hiding text comparisons.
    #[expect(
        clippy::indexing_slicing,
        reason = "the position counts down from the number of aliases"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub(super) fn collect<E>(
        group: &AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let primary = group.value_claims(
            &mut |claim, _| {
                Ok(match claim.content().value() {
                    FactValue::Name {
                        name,
                        role: NameRole::Primary,
                    } => Some(name),
                    _ => None,
                })
            },
            checkpoint,
        )?;
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = group.memory;
        let frame_bytes = size_of::<Self>()
            - size_of::<CheckedValueClaims<'claims, 'memory, 'resources, A, SymbolName>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let suppressed = group.suppressed(None, checkpoint)?;
        let mut count = 0;
        for entry in group.entries() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if matches!(entry.assessment, Assessment::Live(_))
                && matches!(
                    entry.claim.content().value(),
                    FactValue::Name {
                        role: NameRole::Alias,
                        ..
                    }
                )
                && !suppressed
                    .contains(entry.claim.id(), checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?
            {
                count = checked_increment(count, memory)?;
            }
        }
        let bytes = memory
            .checked_product(count as u64, size_of::<(&SymbolName, ClaimId)>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut aliases = Vec::new();
        aliases
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let CheckedValueClaims {
            mut standings,
            proposals,
            memory,
            reservation: claims_reservation,
            frame: claims_frame,
        } = primary;
        for entry in group.entries() {
            checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
            if !matches!(entry.assessment, Assessment::Live(_)) {
                continue;
            }
            let FactValue::Name {
                name,
                role: NameRole::Alias,
            } = entry.claim.content().value()
            else {
                continue;
            };
            if suppressed
                .contains(entry.claim.id(), checkpoint)
                .map_err(ResolutionAdmissionError::Stopped)?
            {
                continue;
            }
            standings = standings.insert(entry.claim.id(), ClaimStanding::Effective, checkpoint)?;
            let mut position = aliases.len();
            while position > 0 {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                let (other, identity): (&SymbolName, ClaimId) = aliases[position - 1];
                let order = other
                    .compare_checked(name, checkpoint)
                    .map_err(ResolutionAdmissionError::Stopped)?;
                if order == Ordering::Less
                    || (order == Ordering::Equal && identity <= entry.claim.id())
                {
                    break;
                }
                position -= 1;
            }
            aliases.push((name, entry.claim.id()));
            for index in (position..aliases.len() - 1).rev() {
                checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
                aliases.swap(index, index + 1);
            }
        }
        drop(suppressed);
        let primary = CheckedValueClaims {
            standings,
            proposals,
            memory,
            reservation: claims_reservation,
            frame: claims_frame,
        };
        Ok(Self {
            primary,
            aliases,
            _reservation: reservation,
            _frame: frame,
        })
    }
}
