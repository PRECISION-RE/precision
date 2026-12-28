use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_claims::AssessedClaims;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_original_type_definition::ScopedOriginalTypeDefinition;
use super::type_property_groups::count_type_properties;
use crate::{FactComponent, FactKind};

/// Admitted original type property contests before evidence constraints.
pub(in crate::arbitration) struct ScopedOriginalTypeDefinitions<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    properties: Vec<ScopedOriginalTypeDefinition<'claims, 'memory, 'resources, A>>,
    memory: &'memory precision_resource_bounds::ScopedMemory<'resources, A>,
    _backing: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedOriginalTypeDefinitions<'claims, 'memory, 'resources, A>
{
    /// Ranks shape and width slots under the original workspace.
    pub(in crate::arbitration) fn collect<E>(
        assessed: &AssessedClaims<'claims, 'memory, 'resources, A>,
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
        let count = count_type_properties(assessed, true, checkpoint)?;
        let bytes = memory
            .checked_product(
                count as u64,
                size_of::<ScopedOriginalTypeDefinition<'claims, 'memory, 'resources, A>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let backing = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut properties = Vec::new();
        properties
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        let mut cursor = 0;
        while let Some((fact, group)) = assessed.next_group(&mut cursor, checkpoint)? {
            if fact.kind() != FactKind::DataType {
                continue;
            }
            let crate::Element::Type { .. } = fact.element() else {
                continue;
            };
            let mut property = match fact.component() {
                Some(FactComponent::TypeShape {}) => ScopedOriginalTypeDefinition::Shape {
                    fact,
                    value: group.original_type_shape(checkpoint)?,
                },
                Some(FactComponent::TypeSize {}) => ScopedOriginalTypeDefinition::Size {
                    fact,
                    value: group.original_type_size(checkpoint)?,
                },
                _ => continue,
            };
            property.retire_inline_frames();
            properties.push(property);
        }
        Ok(Self {
            properties,
            memory,
            _backing: backing,
            _frame: frame,
        })
    }

    /// Properties in their original fact order.
    pub(in crate::arbitration) fn properties(
        &self,
    ) -> &[ScopedOriginalTypeDefinition<'claims, 'memory, 'resources, A>] {
        &self.properties
    }

    /// Original workspace holding this collection.
    pub(super) fn memory(&self) -> &'memory precision_resource_bounds::ScopedMemory<'resources, A> {
        self.memory
    }
}
