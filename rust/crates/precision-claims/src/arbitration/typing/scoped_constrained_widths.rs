use precision_binary_model::{BitCount, InputIdentity};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_claims::AssessedClaims;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_fixed_fact::ScopedFixedFact;
use super::type_property_groups::{count_type_properties, is_type_property};
use crate::FactKey;

/// Width contests after evidence refutation, held under the original account.
pub(in crate::arbitration) struct ScopedConstrainedWidths<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    widths: Vec<(
        FactKey,
        ScopedFixedFact<'claims, 'memory, 'resources, A, BitCount>,
    )>,
    _backing: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedConstrainedWidths<'claims, 'memory, 'resources, A>
{
    /// Ranks each independent type width against its eligible evidence.
    pub(in crate::arbitration) fn collect<E>(
        assessed: &AssessedClaims<'claims, 'memory, 'resources, A>,
        analysed: &[InputIdentity],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = assessed.memory();
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let count = count_type_properties(assessed, false, checkpoint)?;
        let bytes = memory
            .checked_product(
                count as u64,
                size_of::<(
                    FactKey,
                    ScopedFixedFact<'claims, 'memory, 'resources, A, BitCount>,
                )>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let backing = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut widths = Vec::new();
        widths
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut cursor = 0;
        while let Some((fact, group)) = assessed.next_group(&mut cursor, checkpoint)? {
            if !is_type_property(fact, false) {
                continue;
            }
            let mut width = group.constrained_type_size(analysed, checkpoint)?;
            width.retire_inline_frames();
            widths.push((fact, width));
        }
        Ok(Self {
            widths,
            _backing: backing,
            _frame: frame,
        })
    }

    /// Width contests in their original fact order.
    pub(in crate::arbitration) fn widths(
        &self,
    ) -> &[(
        FactKey,
        ScopedFixedFact<'claims, 'memory, 'resources, A, BitCount>,
    )] {
        &self.widths
    }
}
