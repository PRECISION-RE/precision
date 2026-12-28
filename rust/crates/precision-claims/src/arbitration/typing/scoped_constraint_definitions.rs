use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_types::TypeId;

use super::super::ordered_identity_merge;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::effective_type_property::EffectiveTypeProperty;
use super::{ScopedConstraintComparisons, ScopedTypeGraph, ScopedTypeProperty};
use crate::DataTypeAssertion;

/// Effective definition properties consulted by constraint comparisons.
pub(in crate::arbitration) struct ScopedConstraintDefinitions<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    properties: Vec<ScopedTypeProperty<'memory, 'resources, A>>,
    _unused_slots: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedConstraintDefinitions<'memory, 'resources, A>
{
    /// Retains only effective properties of the distinct consulted definitions.
    pub(in crate::arbitration) fn collect<E>(
        comparisons: &ScopedConstraintComparisons<'memory, 'resources, A>,
        integer_checks: &[precision_types::ScopedIntegerTypeCheck<
            MemoryReservation<'memory, 'resources, A>,
        >],
        graph: &ScopedTypeGraph<'_, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = graph.memory();
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let scratch = memory
            .reserve(
                (size_of::<Vec<usize>>()
                    + size_of::<Vec<TypeId>>()
                    + size_of::<Vec<ScopedTypeProperty<'memory, 'resources, A>>>()
                    + size_of::<[MemoryReservation<'memory, 'resources, A>; 3]>()
                    + size_of::<DataTypeAssertion>()) as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let comparison_count = comparisons.comparisons().len();
        let cursor_count = super::super::checked_entry_count::checked_add(
            comparison_count,
            integer_checks.len(),
            memory,
        )?;
        let (cursor_guard, mut cursors) =
            ordered_identity_merge::cursors(cursor_count, memory, checkpoint)?;
        let value_at = |index: usize, cursor: usize| {
            if index < comparison_count {
                comparisons
                    .comparisons()
                    .get(index)?
                    .comparison()
                    .definitions()
                    .get(cursor)
                    .copied()
            } else {
                integer_checks
                    .get(index - comparison_count)?
                    .definitions()
                    .get(cursor)
                    .copied()
            }
        };
        let (identity_guard, identities) =
            ordered_identity_merge::collect(&mut cursors, &value_at, memory, checkpoint)?;
        let property_count = Self::property_count(graph, &identities, checkpoint)?;
        let (unused_slots, properties) =
            Self::copy_properties(graph, &identities, property_count, checkpoint)?;
        drop(identities);
        drop(identity_guard);
        drop(cursors);
        drop(cursor_guard);
        drop(scratch);
        Ok(Self {
            properties,
            _unused_slots: unused_slots,
            _frame: frame,
        })
    }

    /// Counts only the resolved properties whose definitions were consulted.
    fn property_count<E>(
        graph: &ScopedTypeGraph<'_, 'memory, 'resources, A>,
        identities: &[TypeId],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<usize, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let memory = graph.memory();
        let mut property_count = 0;
        super::effective_type_properties::visit(
            graph.original(),
            graph.widths(),
            &mut |property, checkpoint| {
                let type_id = match property {
                    EffectiveTypeProperty::Shape { type_id, .. }
                    | EffectiveTypeProperty::Size { type_id, .. } => type_id,
                };
                if contains(identities, type_id, &mut || checkpoint())
                    .map_err(ResolutionAdmissionError::Stopped)?
                {
                    property_count = super::super::checked_entry_count::checked_increment(
                        property_count,
                        memory,
                    )?;
                }
                Ok(())
            },
            checkpoint,
        )?;
        Ok(property_count)
    }

    /// Replays the same property order and transfers each reserved slot to the copied property.
    fn copy_properties<E>(
        graph: &ScopedTypeGraph<'_, 'memory, 'resources, A>,
        identities: &[TypeId],
        property_count: usize,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        ordered_identity_merge::Admitted<
            'memory,
            'resources,
            A,
            ScopedTypeProperty<'memory, 'resources, A>,
        >,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let memory = graph.memory();
        let slot_size = size_of::<ScopedTypeProperty<'memory, 'resources, A>>() as u64;
        let property_bytes = memory
            .checked_product(property_count as u64, slot_size)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut unused_slots = memory
            .reserve(property_bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut properties = Vec::new();
        properties
            .try_reserve_exact(property_count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        super::effective_type_properties::visit(
            graph.original(),
            graph.widths(),
            &mut |property, checkpoint| {
                let (type_id, fact, assertion, claims) = match property {
                    EffectiveTypeProperty::Shape {
                        type_id,
                        fact,
                        support,
                    } => (
                        type_id,
                        fact,
                        DataTypeAssertion::Shape {
                            shape: *support.value(),
                        },
                        support.claims(),
                    ),
                    EffectiveTypeProperty::Size {
                        type_id,
                        fact,
                        support,
                    } => (
                        type_id,
                        fact,
                        DataTypeAssertion::Size {
                            bits: *support.value(),
                        },
                        support.claims(),
                    ),
                };
                if contains(identities, type_id, &mut || checkpoint())
                    .map_err(ResolutionAdmissionError::Stopped)?
                {
                    if properties.len() == property_count {
                        let actual = super::super::checked_entry_count::checked_increment(
                            property_count,
                            memory,
                        )?;
                        return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                            expected: property_count,
                            actual,
                        });
                    }
                    let property =
                        ScopedTypeProperty::copy(fact, &assertion, claims, memory, &mut || {
                            checkpoint()
                        })?;
                    properties.push(property);
                    if !unused_slots.shrink(slot_size) {
                        return Err(ResolutionAdmissionError::ConstraintSlotAccounting);
                    }
                }
                Ok(())
            },
            checkpoint,
        )?;
        if properties.len() != property_count {
            return Err(ResolutionAdmissionError::ConstraintSupportReplay {
                expected: property_count,
                actual: properties.len(),
            });
        }
        Ok((unused_slots, properties))
    }

    pub(in crate::arbitration) fn properties(
        &self,
    ) -> &[ScopedTypeProperty<'memory, 'resources, A>] {
        &self.properties
    }
    pub(in crate::arbitration) fn wire_properties(&self) -> &dyn precision_wire_model::WireValue {
        &self.properties
    }
}

fn contains<E>(
    identities: &[TypeId],
    target: TypeId,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<bool, E> {
    for &identity in identities {
        checkpoint()?;
        if identity == target {
            return Ok(true);
        }
        if identity > target {
            return Ok(false);
        }
    }
    Ok(false)
}
