use std::{cell::Cell, ops::ControlFlow};

use crate::traversal::root_scope::Located;
use crate::{BufferedSourceError, Projection, ScratchGrant, TypedFailureCapture};

pub(super) fn selection_bytes() -> Result<usize, crate::ProjectionError> {
    selection_or_delivery_bytes(0)
}

pub(super) fn selection_or_delivery_bytes(
    delivery: usize,
) -> Result<usize, crate::ProjectionError> {
    let selection =
        size_of::<BufferedSourceError>() + size_of::<Result<bool, crate::ProjectionError>>();
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<(&TypedFailureCapture, &Cell<Option<BufferedSourceError>>)>(),
            size_of::<ControlFlow<()>>(),
            selection.max(delivery),
        ],
    )?;
    usize::try_from(bytes).map_err(|_| crate::ProjectionError::WorkspaceSizeOverflow)
}

pub(super) fn select_failure(
    capture: &TypedFailureCapture,
    selected: &Cell<Option<BufferedSourceError>>,
    source: BufferedSourceError,
) -> ControlFlow<()> {
    if selected.get().is_some() {
        return ControlFlow::Break(());
    }
    let failure = match capture.capture() {
        Ok(true) => Some(source),
        Ok(false) => None,
        Err(protocol) => Some(protocol.into()),
    };
    selected.set(failure);
    ControlFlow::Break(())
}

pub(super) fn finish_acquisition(
    result: Result<Result<Projection, BufferedSourceError>, Located>,
    frame: ScratchGrant<'_>,
    capture: &TypedFailureCapture,
    selected: &Cell<Option<BufferedSourceError>>,
) -> Result<Projection, BufferedSourceError> {
    let outcome = match selected.take() {
        Some(source) => Err(source),
        None => match result {
            Ok(outcome) => outcome,
            Err(source) => Err(source.cause.into()),
        },
    };
    let outcome = match outcome {
        Err(source) if capture.owns_stop() => Err(source),
        Err(source) => match crate::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => Err(source),
            Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
            Err(protocol) => Err(protocol.into()),
        },
        success => success,
    };
    drop(frame);
    if outcome.is_ok() && crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    outcome
}
