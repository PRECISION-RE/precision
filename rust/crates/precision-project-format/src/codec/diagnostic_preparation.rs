use super::refusal_transfer::RefusalTransfer;
use std::{alloc::Layout, any::Any, ops::ControlFlow, sync::atomic::AtomicUsize};

use super::diagnostic_reservation::DiagnosticReservation;
use precision_resource_bounds::{MemoryDetachError, ResourceAdmission, ScopedMemory};
use precision_wire_model::SourceDiagnosticParts;
use triomphe::{Arc, UniqueArc};
use unsize::{CoerceUnsize, Coercion};

/// Borrows the original Format registration under its exclusive diagnostic lease.
///
/// # Errors
/// The lease does not carry unique Format custody.
pub fn diagnostic_reservation(
    lease: &mut precision_wire_model::SourceDiagnosticLease,
) -> Result<
    &mut precision_resource_bounds::DetachedMemoryReservation,
    precision_wire_model::SourceDiagnosticFinalizationError,
> {
    lease
        .provider_owner_mut()?
        .downcast_mut::<DiagnosticReservation>()
        .and_then(|owner| owner.0.as_mut())
        .ok_or(precision_wire_model::SourceDiagnosticFinalizationError::OwnerTypeMismatch)
}

/// Original refusal while preparing one independent diagnostic owner.
#[derive(Debug, thiserror::Error)]
pub enum DiagnosticPreparationError<Admission: std::error::Error + 'static> {
    /// The original workspace refused admission.
    #[error("diagnostic workspace admission refused")]
    Admission(#[source] Admission),
    /// The owner allocation layout cannot be represented.
    #[error("diagnostic owner layout cannot be represented")]
    Layout,
    /// The original allocator refused the owner allocation.
    #[error("diagnostic owner allocation failed")]
    Allocation(#[source] triomphe::AllocError),
    /// The original workspace could not detach its exact reservation.
    #[error("diagnostic ownership transfer failed")]
    Detach(#[source] MemoryDetachError<Admission>),
    /// Original scoped preparation failure.
    #[error("diagnostic preparation projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
}

#[expect(
    clippy::expect_used,
    reason = "retirement holds the only handle to the owner type that was stored"
)]
fn retire(mut owner: Arc<dyn Any + Send + Sync>) {
    let slot = Arc::get_mut(&mut owner).expect("diagnostic owner is unique");
    let custody = slot
        .downcast_mut::<DiagnosticReservation>()
        .expect("diagnostic owner has its original type")
        .0
        .take();
    drop(owner);
    drop(custody);
}

fn admission<State, Error: std::error::Error + 'static>(
    state: &mut (
        &mut State,
        fn(&mut State, DiagnosticPreparationError<Error>),
    ),
    source: Error,
) {
    (state.1)(state.0, DiagnosticPreparationError::Admission(source));
}

fn detached<State, Error: std::error::Error + 'static>(
    state: &mut RefusalTransfer<'_, State, DiagnosticPreparationError<Error>>,
    source: MemoryDetachError<Error>,
) {
    (state.0.1)(state.0.0, DiagnosticPreparationError::Detach(source));
}

fn checkpoint<State, Error: std::error::Error + 'static>(
    state: &mut RefusalTransfer<'_, State, DiagnosticPreparationError<Error>>,
) -> ControlFlow<()> {
    (state.1)(state.0.0)
}

/// Bytes for the caller-owned preparation and result handoff.
pub(super) fn bootstrap_bytes<A: ResourceAdmission + ?Sized, State>()
-> Result<u64, precision_wire_model::ProjectionError> {
    // TODO: Complete promotion, refusal and release-reentry overlap under the original account.
    const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<State>(),
                size_of::<&mut State>(),
                size_of::<fn(&mut State, DiagnosticPreparationError<A::Error>)>(),
                size_of::<fn(&mut State) -> ControlFlow<()>>(),
                size_of::<(
                    &mut State,
                    fn(&mut State, DiagnosticPreparationError<A::Error>),
                )>(),
                size_of::<(
                    (
                        &mut State,
                        fn(&mut State, DiagnosticPreparationError<A::Error>),
                    ),
                    fn(&mut State) -> ControlFlow<()>,
                )>(),
                size_of::<Layout>(),
                size_of::<Option<Layout>>(),
                size_of::<Option<u64>>(),
                size_of::<u64>(),
                size_of::<u64>(),
                size_of::<u64>(),
                size_of::<Result<u64, A::Error>>(),
                size_of::<Result<u64, A::Error>>(),
                size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
                size_of::<Option<precision_resource_bounds::MemoryReservation<'_, '_, A>>>(),
                size_of::<Result<UniqueArc<DiagnosticReservation>, triomphe::AllocError>>(),
                size_of::<UniqueArc<DiagnosticReservation>>(),
                size_of::<DiagnosticReservation>(),
                size_of::<SourceDiagnosticParts>(),
                size_of::<Option<SourceDiagnosticParts>>(),
                size_of::<Option<SourceDiagnosticParts>>(),
            ],
        )
    }
}

/// Admits the preparation frame before creating the diagnostic owner.
pub(super) fn prepare_with_bootstrap<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    count: u64,
    element_size: u64,
    state: &mut State,
    select: fn(&mut State, DiagnosticPreparationError<A::Error>),
    check: fn(&mut State) -> ControlFlow<()>,
) -> Result<Option<SourceDiagnosticParts>, precision_wire_model::ScratchRefusal> {
    if check(state).is_break() {
        return Ok(None);
    }
    let bytes = match bootstrap_bytes::<A, State>() {
        Ok(bytes) => bytes,
        Err(source) => {
            select(state, DiagnosticPreparationError::Projection(source));
            return Err(precision_wire_model::ScratchRefusal);
        }
    };
    let mut selection = (state, select);
    let frame = memory.reserve_with_failure(bytes, &mut selection, admission::<State, A::Error>);
    if check(selection.0).is_break() {
        return Ok(None);
    }
    let Some(frame) = frame else {
        return Err(precision_wire_model::ScratchRefusal);
    };
    let prepared = prepare(memory, count, element_size, selection.0, selection.1, check);
    drop(frame);
    if check(selection.0).is_break() {
        drop(prepared);
        return Ok(None);
    }
    prepared
        .map(Some)
        .ok_or(precision_wire_model::ScratchRefusal)
}

/// Finalizes one owner through its original workspace and admission.
pub(super) fn finalize<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    owner: &mut (dyn Any + Send + Sync),
    state: &mut State,
    select: fn(&mut State, DiagnosticPreparationError<A::Error>),
) -> Result<ControlFlow<(), bool>, precision_wire_model::SourceDiagnosticFinalizationError> {
    use precision_resource_bounds::DetachedMemoryAdoptionError;
    use precision_wire_model::SourceDiagnosticFinalizationError;

    let slot = owner
        .downcast_mut::<DiagnosticReservation>()
        .ok_or(SourceDiagnosticFinalizationError::OwnerTypeMismatch)?;
    let custody = slot
        .0
        .as_mut()
        .ok_or(SourceDiagnosticFinalizationError::OwnerTypeMismatch)?;
    match custody.adopt(memory) {
        Ok(adopted) => Ok(ControlFlow::Continue(adopted)),
        Err(DetachedMemoryAdoptionError::WorkspaceMismatch) => {
            Err(SourceDiagnosticFinalizationError::WorkspaceMismatch)
        }
        Err(DetachedMemoryAdoptionError::Admission(source)) => {
            select(state, DiagnosticPreparationError::Admission(source));
            Err(SourceDiagnosticFinalizationError::Scratch(
                precision_wire_model::ScratchRefusal,
            ))
        }
    }
}

/// Prepares one original-account owner before the diagnostic payload exists.
///
/// The caller admits the complete preparation, callback, result and handoff frames.
pub(super) fn prepare<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    count: u64,
    element_size: u64,
    state: &mut State,
    select: fn(&mut State, DiagnosticPreparationError<A::Error>),
    check: fn(&mut State) -> ControlFlow<()>,
) -> Option<SourceDiagnosticParts> {
    if check(state).is_break() {
        return None;
    }
    let payload = match memory.checked_product(count, element_size) {
        Ok(payload) => payload,
        Err(source) => {
            select(state, DiagnosticPreparationError::Admission(source));
            return None;
        }
    };
    if check(state).is_break() {
        return None;
    }
    let control = Layout::new::<AtomicUsize>()
        .extend(Layout::new::<DiagnosticReservation>())
        .ok()
        .and_then(|(layout, _)| u64::try_from(layout.pad_to_align().size()).ok());
    let Some(control) = control else {
        select(state, DiagnosticPreparationError::Layout);
        return None;
    };
    let bytes = match memory.checked_bytes(payload, control) {
        Ok(bytes) => bytes,
        Err(source) => {
            select(state, DiagnosticPreparationError::Admission(source));
            return None;
        }
    };
    if check(state).is_break() {
        return None;
    }
    let mut selection = (state, select);
    let mut reservation =
        memory.reserve_with_failure(bytes, &mut selection, admission::<State, A::Error>)?;
    if check(selection.0).is_break() {
        return None;
    }
    let mut owner = match UniqueArc::try_new(DiagnosticReservation(None)) {
        Ok(owner) => owner,
        Err(source) => {
            (selection.1)(selection.0, DiagnosticPreparationError::Allocation(source));
            return None;
        }
    };
    if check(selection.0).is_break() {
        return None;
    }
    let mut transfer = (selection, check);
    let custody = reservation.detach_with_failure(
        &mut transfer,
        detached::<State, A::Error>,
        checkpoint::<State, A::Error>,
    )?;
    if check(transfer.0.0).is_break() {
        return None;
    }
    owner.0 = Some(custody);
    let owner = owner
        .shareable()
        .unsize(Coercion!(to dyn Any + Send + Sync));
    Some((owner, retire))
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds};

    fn select(
        slot: &mut Option<DiagnosticPreparationError<ResourceBoundError>>,
        source: DiagnosticPreparationError<ResourceBoundError>,
    ) {
        *slot = Some(source);
    }

    fn continue_preparation(
        _: &mut Option<DiagnosticPreparationError<ResourceBoundError>>,
    ) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    #[test]
    fn prepared_owner_releases_its_exact_original_workspace_after_retirement() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let mut failure = None;
        let parts =
            prepare_with_bootstrap(&memory, 3, 8, &mut failure, select, continue_preparation)
                .unwrap()
                .expect("diagnostic owner");
        assert!(failure.is_none());
        assert!(memory.retained_bytes() > 4);
        let (mut owner, retire) = parts;
        let other = ScopedMemory::new(&bounds);
        let raw = Arc::get_mut(&mut owner).expect("unique owner");
        assert!(matches!(
            finalize(&other, raw, &mut failure, select),
            Err(precision_wire_model::SourceDiagnosticFinalizationError::WorkspaceMismatch)
        ));
        assert!(matches!(
            finalize(&memory, raw, &mut failure, select),
            Ok(ControlFlow::Continue(false))
        ));
        assert!(failure.is_none());
        retire(owner);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn refused_bootstrap_preserves_its_original_admission() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let memory = ScopedMemory::new(&bounds);
        let mut failure = None;
        assert!(
            prepare_with_bootstrap(&memory, 1, 8, &mut failure, select, continue_preparation)
                .is_err()
        );
        assert!(matches!(
            failure,
            Some(DiagnosticPreparationError::Admission(
                ResourceBoundError::LimitReached { .. }
            ))
        ));
        assert_eq!(memory.retained_bytes(), 0);
    }
}
