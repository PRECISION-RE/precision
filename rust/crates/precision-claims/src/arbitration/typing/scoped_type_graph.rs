use precision_binary_model::BitCount;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_types::{TypeDefinition, TypeId, TypeShape};

use super::super::assessed_claims::AssessedClaims;
use super::super::checked_entry_count::checked_increment;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_constrained_widths::ScopedConstrainedWidths;
use super::scoped_original_type_definitions::ScopedOriginalTypeDefinitions;

/// Resolved definition graph while both source contest owners remain admitted.
pub(in crate::arbitration) struct ScopedTypeGraph<
    'claims,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    graph: Vec<(TypeId, TypeDefinition)>,
    original: ScopedOriginalTypeDefinitions<'claims, 'memory, 'resources, A>,
    widths: ScopedConstrainedWidths<'claims, 'memory, 'resources, A>,
    _backing: MemoryReservation<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedTypeGraph<'claims, 'memory, 'resources, A>
{
    /// Builds ordered effective shapes and evidence-constrained widths.
    pub(in crate::arbitration) fn collect<E>(
        assessed: &AssessedClaims<'claims, 'memory, 'resources, A>,
        analysed: &[precision_binary_model::InputIdentity],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let memory = assessed.memory();
        let frame_bytes = size_of::<Self>()
            - size_of::<ScopedOriginalTypeDefinitions<'claims, 'memory, 'resources, A>>()
            - size_of::<ScopedConstrainedWidths<'claims, 'memory, 'resources, A>>();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let original = ScopedOriginalTypeDefinitions::collect(assessed, checkpoint)?;
        let widths = ScopedConstrainedWidths::collect(assessed, analysed, checkpoint)?;
        let mut count = 0;
        let mut previous = None;
        visit_properties(
            &original,
            &widths,
            &mut |type_id, shape, size| {
                if (shape.is_some() || size.is_some()) && previous != Some(type_id) {
                    count = checked_increment(count, memory)?;
                    previous = Some(type_id);
                }
                Ok(())
            },
            checkpoint,
        )?;
        let bytes = memory
            .checked_product(count as u64, size_of::<(TypeId, TypeDefinition)>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let backing = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let mut graph: Vec<(TypeId, TypeDefinition)> = Vec::new();
        graph
            .try_reserve_exact(count)
            .map_err(ResolutionAdmissionError::Allocation)?;
        visit_properties(
            &original,
            &widths,
            &mut |type_id, shape, size| {
                if shape.is_none() && size.is_none() {
                    return Ok(());
                }
                if let Some((last_id, definition)) = graph.last_mut()
                    && *last_id == type_id
                {
                    *definition = TypeDefinition::builder()
                        .maybe_shape(shape.or(definition.shape()))
                        .maybe_size(size.or(definition.size()))
                        .build();
                } else {
                    graph.push((
                        type_id,
                        TypeDefinition::builder()
                            .maybe_shape(shape)
                            .maybe_size(size)
                            .build(),
                    ));
                }
                Ok(())
            },
            checkpoint,
        )?;
        Ok(Self {
            graph,
            original,
            widths,
            _backing: backing,
            _frame: frame,
        })
    }

    /// Ordered effective definitions suitable for checked type traversal.
    #[cfg(test)]
    pub(in crate::arbitration) fn graph(&self) -> &[(TypeId, TypeDefinition)] {
        &self.graph
    }

    /// Original workspace retaining the effective graph and its definitions.
    pub(in crate::arbitration) fn memory(
        &self,
    ) -> &'memory precision_resource_bounds::ScopedMemory<'resources, A> {
        self.original.memory()
    }

    /// Original contests retained for constraint evidence.
    pub(in crate::arbitration) fn original(
        &self,
    ) -> &ScopedOriginalTypeDefinitions<'claims, 'memory, 'resources, A> {
        &self.original
    }

    /// Constrained width contests retained with the graph.
    pub(in crate::arbitration) fn widths(
        &self,
    ) -> &ScopedConstrainedWidths<'claims, 'memory, 'resources, A> {
        &self.widths
    }

    fn admit<E>(
        &self,
        count: usize,
        size: usize,
    ) -> Result<MemoryReservation<'memory, 'resources, A>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let memory = self.original.memory();
        let bytes = memory
            .checked_product(count as u64, size as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)
    }

    /// Compares effective definitions under their original workspace and checkpoint.
    pub(in crate::arbitration) fn compare<E>(
        &self,
        left: TypeId,
        right: TypeId,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        precision_types::ScopedTypeComparison<MemoryReservation<'memory, 'resources, A>>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let memory = self.original.memory();
        let compared = precision_types::TypeComparison::compare_scoped(
            left,
            right,
            &self.graph,
            &mut |count, size| self.admit(count, size),
            &mut |count| checked_increment(count, memory),
            &mut || checkpoint().map_err(ResolutionAdmissionError::Stopped),
        );
        compared.map_err(map_graph_error)
    }

    /// Checks an integer against effective definitions under the original workspace.
    pub(in crate::arbitration) fn check_integer<E>(
        &self,
        value: &precision_types::IntegerValue,
        type_id: TypeId,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        precision_types::ScopedIntegerTypeCheck<MemoryReservation<'memory, 'resources, A>>,
        ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        let memory = self.original.memory();
        let checked = precision_types::IntegerTypeCheck::check_scoped(
            value,
            type_id,
            &self.graph,
            &mut |count, size| self.admit(count, size),
            &mut |count| checked_increment(count, memory),
            &mut || checkpoint().map_err(ResolutionAdmissionError::Stopped),
        );
        checked.map_err(|error| match error {
            precision_types::CheckedIntegerTypeError::Graph(error) => map_graph_error(error),
            precision_types::CheckedIntegerTypeError::Integer(
                precision_types::CheckedIntegerError::Stopped(error),
            ) => error,
            precision_types::CheckedIntegerTypeError::Integer(
                precision_types::CheckedIntegerError::Allocation(error),
            ) => ResolutionAdmissionError::Allocation(error),
            precision_types::CheckedIntegerTypeError::Integer(
                precision_types::CheckedIntegerError::Invalid(error),
            ) => ResolutionAdmissionError::IntegerEncoding(error),
        })
    }
}

fn map_graph_error<E: std::error::Error + 'static>(
    error: precision_types::CheckedTypeError<ResolutionAdmissionError<E>>,
) -> ResolutionAdmissionError<E> {
    match error {
        precision_types::CheckedTypeError::Stopped(error) => error,
        precision_types::CheckedTypeError::Allocation(error) => {
            ResolutionAdmissionError::Allocation(error)
        }
        precision_types::CheckedTypeError::InvalidIncrement { current, returned } => {
            ResolutionAdmissionError::TypeCountMismatch { current, returned }
        }
        precision_types::CheckedTypeError::GraphNotOrdered { index } => {
            ResolutionAdmissionError::TypeGraphOrder { index }
        }
    }
}

fn visit_properties<A, E>(
    original: &ScopedOriginalTypeDefinitions<'_, '_, '_, A>,
    widths: &ScopedConstrainedWidths<'_, '_, '_, A>,
    visit: &mut impl FnMut(
        TypeId,
        Option<TypeShape>,
        Option<BitCount>,
    ) -> Result<(), ResolutionAdmissionError<E>>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<(), ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    super::effective_type_properties::visit(
        original,
        widths,
        &mut |property, _| match property {
            super::effective_type_property::EffectiveTypeProperty::Shape {
                type_id,
                support,
                ..
            } => visit(type_id, Some(*support.value()), None),
            super::effective_type_property::EffectiveTypeProperty::Size {
                type_id,
                support,
                ..
            } => visit(type_id, None, Some(*support.value())),
        },
        checkpoint,
    )
}
