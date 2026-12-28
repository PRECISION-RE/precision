use precision_claims::NamespaceId;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_store::StoreRead;
use precision_wire_model::{SourceContext, WireValue};
use std::ops::ControlFlow;

use super::metadata_source::with_metadata_source_in;
use crate::derived::FamilyTables;
use crate::{DerivedError, JournalError, NamespaceSource};

/// Actual logical state and observed producing metadata, borrowed sequentially in the original account.
pub(crate) fn visit_namespace_lifecycle_sources(
    reader: &impl StoreRead,
    tables: &FamilyTables,
    namespace: &NamespaceId,
    frame: &MemoryReservation<'_, '_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    mut control: impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, JournalError>,
    mut production: impl FnMut(
        &SourceContext<'_>,
        &dyn WireValue,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    let callbacks = size_of_val(&control) + size_of_val(&production);
    let consume = move |source: &super::metadata_source::NamespaceMetadataSource<'_, '_, '_, _>,
                        checkpoint: &dyn Fn() -> Result<(), JournalError>| {
        let ControlFlow::Continue(control) =
            source.visit_control(checkpoint, |context, value| control(context, value))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        control?;
        let ControlFlow::Continue(production) =
            source.visit_production(checkpoint, |context, value| production(context, value))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        production.ok_or_else(|| DerivedError::RouteWithoutHeader {
            namespace: source.namespace(),
        })??;
        Ok::<_, JournalError>(ControlFlow::Continue(()))
    };
    let memory = frame.workspace();
    let receiver = size_of::<Result<ControlFlow<()>, JournalError>>() + callbacks;
    let outcome = if frame.retained_bytes() >= receiver as u64 {
        with_metadata_source_in::<true, _, _, _>(
            reader,
            tables,
            namespace,
            NamespaceSource::Observed,
            memory,
            checkpoint,
            (consume, callbacks, None),
        )
    } else {
        with_metadata_source_in::<false, _, _, _>(
            reader,
            tables,
            namespace,
            NamespaceSource::Observed,
            memory,
            checkpoint,
            (consume, 0, None),
        )
    }?;
    match outcome {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(outcome) => outcome.map(ControlFlow::Continue),
    }
}
