//! Selected current recipes consumed after each common namespace assessment.

mod consumer_stop;

use precision_claims::{SelectedAnalysis, SelectedAnalysisSet};
use precision_resource_bounds::ScopedMemory;
use precision_store::StoreRead;
use std::ops::ControlFlow;

use super::catalog_identity::{CensusBudget, catalog_projection};
use crate::{JournalError, RecipeSource};

/// Visits selected current recipes without retaining historical metadata or outcome rows.
pub(crate) fn visit_selected_current_recipes<V>(
    reader: &impl StoreRead,
    selected: &SelectedAnalysisSet,
    bounds: &precision_resource_bounds::ResourceBounds,
    context: &precision_pass_host::PassContext,
    mut visit: impl FnMut(&SelectedAnalysis, &RecipeSource<'_, '_, '_>) -> Result<ControlFlow<()>, V>,
) -> Result<ControlFlow<(), Result<crate::AnalysisRevision, V>>, JournalError> {
    let memory = ScopedMemory::new(context);
    let checkpoint = || {
        context
            .checkpoint()
            .map_err(crate::DerivedError::from)
            .map_err(JournalError::from)
    };
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let budget = CensusBudget::new(bounds, &memory);
    let census = ScopedMemory::new(&budget);
    let ControlFlow::Continue(projection) = catalog_projection(
        reader,
        selected,
        &census,
        &checkpoint,
        Some(&mut |_| Ok(ControlFlow::Continue(()))),
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(_frame) = admit_consumer(&memory, &visit, &checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let revision_reservation = memory.reserve(size_of::<crate::AnalysisRevision>() as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut revision_reservation = revision_reservation.map_err(crate::DerivedError::from)?;
    let mut consumer_failure = None;
    let scoped = precision_wire_model::with_typed_failure_scope(|capture| {
        let projected = projection.visit(&checkpoint, |namespace, tables| {
            let selections = selected.selections();
            let Some(selection) = selections
                .binary_search_by_key(&namespace, |entry| entry.namespace)
                .ok()
                .and_then(|position| selections.get(position))
            else {
                return Ok(ControlFlow::Continue(()));
            };
            super::editions::visit_observed_current_recipe(
                reader,
                tables,
                namespace,
                &memory,
                &mut |recipe| match visit(selection, recipe) {
                    Ok(flow) => Ok(flow),
                    Err(source) => match capture.capture() {
                        Ok(true) => {
                            consumer_failure = Some(source);
                            Ok(ControlFlow::Break(()))
                        }
                        Ok(false) => Ok(ControlFlow::Break(())),
                        Err(source) => Err(crate::DerivedError::from(source).into()),
                    },
                },
            )
        });
        if consumer_failure.is_some() {
            return Err(consumer_stop::ConsumerStop::Consumer);
        }
        let ControlFlow::Continue(()) = projected.map_err(consumer_stop::ConsumerStop::from)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if crate::derived::checked_checkpoint(&mut || checkpoint())
            .map_err(consumer_stop::ConsumerStop::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let sequence = crate::tables::last_sequence(reader, bounds)
            .map_err(consumer_stop::ConsumerStop::from)?;
        if !revision_reservation
            .adopt()
            .map_err(crate::DerivedError::from)
            .map_err(JournalError::from)
            .map_err(consumer_stop::ConsumerStop::from)?
        {
            return Err(consumer_stop::ConsumerStop::from(JournalError::from(
                crate::DerivedError::RetainedMemoryRegistrationMissing,
            )));
        }
        let revision = crate::AnalysisRevision::builder()
            .canonical(sequence)
            .incarnation(projection.root.incarnation())
            .derived(projection.root.revision())
            .view(projection.view)
            .build();
        Ok(ControlFlow::Continue(revision))
    });
    projected_result(scoped, consumer_failure)
}

/// Admits the visitor, typed stop and result, apart from the revision transferred to the caller.
fn admit_consumer<'memory, 'resources, V>(
    memory: &'memory ScopedMemory<'resources, precision_pass_host::PassContext>,
    visit: &impl FnMut(&SelectedAnalysis, &RecipeSource<'_, '_, '_>) -> Result<ControlFlow<()>, V>,
    checkpoint: &impl Fn() -> Result<(), JournalError>,
) -> Result<
    ControlFlow<
        (),
        precision_resource_bounds::MemoryReservation<
            'memory,
            'resources,
            precision_pass_host::PassContext,
        >,
    >,
    JournalError,
> {
    let frame = memory
        .checked_bytes(
            size_of::<Option<V>>() as u64,
            size_of::<precision_wire_model::TypedFailureCapture>() as u64,
        )
        .and_then(|bytes| {
            memory.checked_bytes(
                bytes,
                size_of::<
                    precision_resource_bounds::MemoryReservation<
                        '_,
                        '_,
                        precision_pass_host::PassContext,
                    >,
                >() as u64,
            )
        })
        .and_then(|bytes| memory.checked_bytes(bytes, size_of_val(visit) as u64))
        .and_then(|bytes| memory.checked_bytes(bytes, size_of_val(checkpoint) as u64))
        .and_then(|bytes| {
            memory.checked_bytes(
                    bytes,
                    (size_of::<
                        Result<ControlFlow<(), Result<crate::AnalysisRevision, V>>, JournalError>,
                    >() - size_of::<crate::AnalysisRevision>()) as u64,
                )
        })
        .and_then(|bytes| {
            memory.checked_bytes(
                bytes,
                size_of::<
                    precision_resource_bounds::MemoryReservation<
                        '_,
                        '_,
                        precision_pass_host::PassContext,
                    >,
                >() as u64,
            )
        })
        .and_then(|bytes| {
            memory.checked_bytes(
                bytes,
                size_of::<
                    precision_wire_model::TypedFailureBoundaryError<consumer_stop::ConsumerStop>,
                >() as u64,
            )
        });
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(crate::DerivedError::from)?;
    let reservation = memory.reserve(frame);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(
        reservation.map_err(crate::DerivedError::from)?,
    ))
}

/// Returns the visitor's failure before considering a later stop of the traversal.
fn projected_result<V>(
    scoped: Result<
        ControlFlow<(), crate::AnalysisRevision>,
        precision_wire_model::TypedFailureBoundaryError<consumer_stop::ConsumerStop>,
    >,
    consumer_failure: Option<V>,
) -> Result<ControlFlow<(), Result<crate::AnalysisRevision, V>>, JournalError> {
    match scoped {
        Ok(ControlFlow::Continue(value)) => Ok(ControlFlow::Continue(Ok(value))),
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(
            consumer_stop::ConsumerStop::Consumer,
        )) => {
            let cause = consumer_failure.ok_or(crate::DerivedError::UnreportedWitnessStop)?;
            Ok(ControlFlow::Continue(Err(cause)))
        }
        Err(precision_wire_model::TypedFailureBoundaryError::Operation(
            consumer_stop::ConsumerStop::Journal(source),
        )) => Err(source),
        Err(precision_wire_model::TypedFailureBoundaryError::Unreported) => {
            Err(crate::DerivedError::UnreportedWitnessStop.into())
        }
    }
}
