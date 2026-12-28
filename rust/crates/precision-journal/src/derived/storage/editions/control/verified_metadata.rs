use std::{convert::Infallible, ops::ControlFlow};

use precision_binary_model::SHA256_HEX_CHARS;
use precision_project_format::SourceDocument;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{Projection, SourceContext, TypedFailureBoundaryError, WireValue};

use super::{NamespaceControl, proved_edition};
use crate::derived::projection_entry;
use crate::derived::storage::stored_row::checked_replay_source_failure;
use crate::{DerivedError, JournalError, NamespaceState, PendingCause};

const CONFIRMED_FIELD: &[u8] = br#"{"confirmed":"#;
const OBSERVED_FIELD: &[u8] = br#","observed":"#;
const DRIFT_STATE: &[u8] = br#","state":{"cause":{"cause":"drift","confirmed":"#;
const PENDING_SUFFIX: &[u8] = br#"},"state":"pending"}}"#;
const QUOTED_DIGEST_BYTES: usize = SHA256_HEX_CHARS + b"\"\"".len();

#[derive(Debug, thiserror::Error)]
enum DeliveryFailure {
    #[error("the metadata consumer refused the verified control")]
    Consumer,
    #[error(transparent)]
    Original(#[from] JournalError),
}

/// Replays the fixed drift control already verified by its stable metadata view.
pub(in crate::derived::storage::editions) fn visit_drift<A, V, Consumer>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    consume: &mut Consumer,
) -> Result<ControlFlow<(), Option<Result<(), V>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Consumer: FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, V>,
{
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // The marker has two exact offsets, according to the stored confirmed
    // field. Other controls keep the original admission and replay.
    let drift_at = |confirmed: usize| {
        let prefix = CONFIRMED_FIELD.len() + confirmed + OBSERVED_FIELD.len() + QUOTED_DIGEST_BYTES;
        bytes
            .get(prefix..)
            .is_some_and(|state| state.starts_with(DRIFT_STATE))
    };
    if !drift_at(b"null".len()) && !drift_at(QUOTED_DIGEST_BYTES) {
        return Ok(ControlFlow::Continue(None));
    }
    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let recognition = (size_of::<Option<[&[u8]; 4]>>()
        + size_of::<Option<(&[u8], &[u8])>>()
        + size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()) as u64;
    let admitted = memory.reserve(recognition);
    if projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut admitted = admitted.map_err(Into::<DerivedError>::into)?;
    let Some([confirmed, observed, previous, candidate]) = drift_fields(bytes) else {
        return Ok(ControlFlow::Continue(None));
    };
    let state = drift_state_bytes::<A, V, Consumer>();
    if crate::derived::isolation_buffer::grow_projection_checked(
        &mut admitted,
        (state as u64).saturating_sub(recognition),
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let confirmed = (confirmed != b"null")
        .then(|| proved_edition(confirmed, "confirmed"))
        .transpose()?;
    let observed = proved_edition(observed, "observed")?;
    let control = NamespaceControl {
        observed,
        confirmed,
        state: NamespaceState::Pending {
            cause: PendingCause::Drift {
                confirmed: proved_edition(previous, "confirmed")?.identity(),
                observed: proved_edition(candidate, "observed")?.identity(),
            },
        },
    };
    let document = SourceDocument::parse_checked(bytes, memory, checkpoint)
        .map_err(checked_replay_source_failure::<A>)?;
    let ControlFlow::Continue(document) = document else {
        return Ok(ControlFlow::Break(()));
    };
    let mut refused = None;
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let mut capture_refused = None;
        let projected = document.project(&mut |context, _| match consume(context, &control) {
            Ok(flow) => flow,
            Err(cause) => {
                match capture.capture() {
                    Ok(true) => refused = Some(cause),
                    Ok(false) => {}
                    Err(source) => capture_refused = Some(source),
                }
                ControlFlow::Break(())
            }
        });
        if refused.is_some() {
            return Err(DeliveryFailure::Consumer);
        }
        if let Some(cause) = capture_refused {
            return Err(DeliveryFailure::Original(DerivedError::from(cause).into()));
        }
        Ok(ControlFlow::from(
            projected.map_err(checked_replay_source_failure::<A>)?,
        ))
    });
    match outcome {
        Ok(flow) => Ok(flow.map_continue(|()| Some(Ok(())))),
        Err(TypedFailureBoundaryError::Operation(DeliveryFailure::Consumer)) => {
            let cause = refused.ok_or(DerivedError::UnreportedSourceInspection)?;
            Ok(ControlFlow::Continue(Some(Err(cause))))
        }
        Err(TypedFailureBoundaryError::Operation(DeliveryFailure::Original(cause))) => Err(cause),
        Err(TypedFailureBoundaryError::Unreported) => {
            Err(DerivedError::UnreportedSourceInspection.into())
        }
    }
}

fn drift_state_bytes<A: ResourceAdmission + ?Sized, V, Consumer>() -> usize {
    size_of::<NamespaceControl>()
        + size_of::<[&[u8]; 4]>()
        + size_of::<SourceDocument<'_, '_, '_, A, JournalError>>()
        + size_of::<Option<V>>()
        + size_of::<Option<precision_wire_model::ProjectionError>>()
        + size_of::<precision_wire_model::TypedFailureCapture>()
        + size_of::<(
            &SourceDocument<'_, '_, '_, A, JournalError>,
            &NamespaceControl,
            &mut Consumer,
            &mut Option<V>,
        )>()
        + size_of::<(
            &NamespaceControl,
            &mut Consumer,
            &mut Option<V>,
            &mut Option<precision_wire_model::ProjectionError>,
            &precision_wire_model::TypedFailureCapture,
        )>()
        + size_of::<
            Result<
                Projection,
                precision_project_format::SourceError<A::Error, Infallible, JournalError>,
            >,
        >()
        + size_of::<Result<ControlFlow<()>, TypedFailureBoundaryError<DeliveryFailure>>>()
        + size_of::<MemoryReservation<'_, '_, A>>()
}

fn drift_fields(bytes: &[u8]) -> Option<[&[u8]; 4]> {
    let fields = bytes.strip_prefix(CONFIRMED_FIELD)?;
    let (confirmed, fields) = match fields.strip_prefix(b"null") {
        Some(fields) => (b"null".as_slice(), fields),
        None => take_digest(fields)?,
    };
    let (observed, fields) = take_digest(fields.strip_prefix(OBSERVED_FIELD)?)?;
    let (previous, fields) = take_digest(fields.strip_prefix(DRIFT_STATE)?)?;
    let (candidate, suffix) = take_digest(fields.strip_prefix(OBSERVED_FIELD)?)?;
    (suffix == PENDING_SUFFIX).then_some([confirmed, observed, previous, candidate])
}

fn take_digest(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (quoted, remaining) = bytes.split_at_checked(QUOTED_DIGEST_BYTES)?;
    let digits = quoted.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    digits
        .iter()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
        .then_some((quoted, remaining))
}
