use super::refusal_transfer::RefusalTransfer;
use std::{alloc::Layout, any::Any, ops::ControlFlow, sync::atomic::AtomicUsize};

use precision_resource_bounds::{
    MemoryDetachError, MemoryReservation, ResourceAdmission, ScopedMemory,
};
use precision_wire_model::{
    ScopedSourceScratchReceipt, ScratchRefusal, SourcePublicationLoan, SourceScratchReceipt,
};
use triomphe::{Arc, UniqueArc};
use unsize::{CoerceUnsize, Coercion};

use super::{ScratchReservationError, scratch_reservation_backing::ScratchReservationBacking};

pub(super) fn admit_entries<A: ResourceAdmission + ?Sized>(
    memory: &ScopedMemory<'_, A>,
    count: u64,
    refuse: impl FnOnce(A::Error) -> ScratchRefusal,
) -> Result<(), ScratchRefusal> {
    memory.admit_entries(count).map_err(refuse)
}

#[expect(
    clippy::expect_used,
    reason = "retirement holds the only handle to the backing that was stored"
)]
fn retire(mut owner: Arc<dyn Any + Send + Sync>) {
    let backing = Arc::get_mut(&mut owner)
        .expect("source scratch backing is unique")
        .downcast_mut::<ScratchReservationBacking>()
        .expect("source scratch backing retains its type");
    let release_diagnostic = backing.release_diagnostic;
    let payload = backing.payload.take();
    let control = backing.control.take();
    drop(owner);
    debug_assert!(payload.is_some(), "{release_diagnostic}");
    drop(payload);
    drop(control);
}

pub(super) fn receipt_control_bytes() -> Option<u64> {
    Layout::new::<AtomicUsize>()
        .extend(Layout::new::<ScratchReservationBacking>())
        .ok()
        .and_then(|(layout, _)| u64::try_from(layout.pad_to_align().size()).ok())
}

fn local_admission_bytes<A: ResourceAdmission + ?Sized, State>()
-> Result<u64, precision_wire_model::ProjectionError> {
    // The workspace calculation is consumed before its two numbers enter
    // the raw admission. The selection then owns the original state borrow.
    type Select<State, Error> = fn(&mut State, ScratchReservationError<Error>);
    let sizing = size_of::<(&mut State, Select<State, A::Error>)>()
        + size_of::<Result<(u64, u64), precision_wire_model::ProjectionError>>();
    let admitting = size_of::<(u64, u64)>()
        + size_of::<(&mut State, Select<State, A::Error>)>()
        + size_of::<&mut (&mut State, Select<State, A::Error>)>();
    precision_wire_model::checked_workspace_size(0, &[sizing.max(admitting)])
}

pub(super) fn with_local<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    bytes: u64,
    state: &mut State,
    select: fn(&mut State, ScratchReservationError<A::Error>),
    resume: &mut dyn FnMut(),
) -> Result<(), ScratchRefusal> {
    with_local_frame(memory, bytes, 0, state, select, (), move |_| resume())
}

pub(super) fn with_local_phases<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    resident: u64,
    after_admission: u64,
    state: &mut State,
    select: fn(&mut State, ScratchReservationError<A::Error>),
    resume: &mut dyn FnMut(),
) -> Result<(), ScratchRefusal> {
    with_local_frame(
        memory,
        resident,
        after_admission,
        state,
        select,
        (),
        move |_| resume(),
    )
}

pub(super) fn with_lent_local_phases<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    resident: u64,
    after_admission: u64,
    state: &mut State,
    select: fn(&mut State, ScratchReservationError<A::Error>),
    loan: &SourcePublicationLoan<'_>,
    resume: &mut dyn FnMut(),
) -> Result<(), ScratchRefusal> {
    with_local_frame(
        memory,
        resident,
        after_admission,
        state,
        select,
        loan,
        move |_| resume(),
    )
}

pub(super) fn with_prepared_local<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    bytes: u64,
    state: &mut State,
    select: fn(&mut State, ScratchReservationError<A::Error>),
    resume: &mut dyn FnMut(Option<&mut dyn precision_wire_model::LocalScratchFrame>),
) -> Result<(), ScratchRefusal> {
    with_local_frame(memory, bytes, 0, state, select, (), move |frame| {
        resume(Some(frame));
    })
}

trait LocalScratchLoan {
    fn bytes(self) -> u64;
}

impl LocalScratchLoan for () {
    fn bytes(self) -> u64 {
        0
    }
}

impl LocalScratchLoan for &SourcePublicationLoan<'_> {
    fn bytes(self) -> u64 {
        SourcePublicationLoan::bytes(self)
    }
}

fn with_local_frame<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    bytes: u64,
    after_admission: u64,
    state: &mut State,
    select: fn(&mut State, ScratchReservationError<A::Error>),
    loan: impl LocalScratchLoan,
    resume: impl FnOnce(&mut MemoryReservation<'_, '_, A>),
) -> Result<(), ScratchRefusal> {
    let admission_bytes;
    let mut frame = {
        let workspace = local_admission_bytes::<A, State>().and_then(|admission| {
            let retained = precision_wire_model::checked_workspace_size(
                bytes,
                &[
                    size_of::<&ScopedMemory<'_, A>>(),
                    size_of_val(&resume),
                    size_of::<Option<MemoryReservation<'_, '_, A>>>(),
                    size_of_val(&loan),
                ],
            )?;
            // Provider selection completes before the continuation uses its workspace.
            let phase = admission.max(after_admission);
            let attempted = retained
                .checked_add(phase)
                .ok_or(precision_wire_model::ProjectionError::WorkspaceSizeOverflow)?
                .saturating_sub(loan.bytes());
            // The same loan covers the admission and the continuation. Only
            // the unfunded part of the finished admission can be retired.
            Ok((attempted, (phase - after_admission).min(attempted)))
        });
        let (attempted, temporary) = workspace.map_err(|source| {
            select(state, ScratchReservationError::Projection(source));
            ScratchRefusal
        })?;
        let mut selection = (state, select);
        let admitted = memory.reserve_source_scratch_with_failure(
            attempted,
            &mut selection,
            admission::<State, A::Error>,
        );
        admission_bytes = temporary;
        admitted
    };
    // Keep the original Option as the guard's only destination. Its admitted
    // continuation borrows the contained guard instead of moving it to a second slot.
    let Some(frame) = frame.as_mut() else {
        return Err(ScratchRefusal);
    };
    let retired = frame.shrink(admission_bytes);
    debug_assert!(retired);
    resume(frame);
    Ok(())
}

fn admission<State, Error: std::error::Error + 'static>(
    state: &mut (&mut State, fn(&mut State, ScratchReservationError<Error>)),
    source: Error,
) {
    (state.1)(state.0, ScratchReservationError::Admission(source));
}

fn detached<State, Error: std::error::Error + 'static>(
    state: &mut RefusalTransfer<'_, State, ScratchReservationError<Error>>,
    source: MemoryDetachError<Error>,
) {
    (state.0.1)(state.0.0, ScratchReservationError::Detach(source));
}

fn checkpoint<State, Error: std::error::Error + 'static>(
    state: &mut RefusalTransfer<'_, State, ScratchReservationError<Error>>,
) -> ControlFlow<()> {
    (state.1)(state.0.0)
}

fn bootstrap_bytes<A: ResourceAdmission + ?Sized, State, Receipt>()
-> Result<u64, precision_wire_model::ProjectionError> {
    // The state and its selectors move into the transfer tuple.
    let state = size_of::<TransferState<'_, State, A::Error>>();
    let tally = size_of::<(u64, u64)>() + size_of::<Result<u64, A::Error>>();
    // The transfer consumes the option and hands the same receipt to the caller.
    let receipt = size_of::<Option<Receipt>>()
        .max(size_of::<Result<Receipt, ScratchRefusal>>())
        .max(size_of::<Receipt>());
    precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<State>(),
            state,
            tally.max(receipt),
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Option<MemoryReservation<'_, '_, A>>>(),
        ],
    )
}

/// The caller admits its input state and the returned receipt destination.
pub(super) fn reserve<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    count: u64,
    element_size: u64,
    release_diagnostic: &'static str,
    state: &mut State,
    select: fn(&mut State, ScratchReservationError<A::Error>),
    check: fn(&mut State) -> ControlFlow<()>,
) -> Result<SourceScratchReceipt, ScratchRefusal> {
    reserve_with(
        memory,
        count,
        element_size,
        state,
        select,
        check,
        |payload, transfer| {
            if payload.has_unregistered_debit() {
                let bytes = (size_of::<MemoryDetachError<A::Error>>()
                    + size_of::<Option<SourceScratchReceipt>>()
                    + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
                let _detachment = memory
                    .reserve_with_failure(bytes, &mut transfer.0, admission::<State, A::Error>)
                    .ok_or(ScratchRefusal)?;
                payload
                    .detach_source_debit_with_failure(
                        transfer,
                        detached::<State, A::Error>,
                        checkpoint::<State, A::Error>,
                    )
                    .ok_or(ScratchRefusal)
            } else {
                retain_owned(memory, payload, release_diagnostic, transfer)
            }
        },
    )
}

/// Reserves scratch whose receipt can borrow the original workspace.
pub(super) fn reserve_scoped<'workspace, A: ResourceAdmission + ?Sized, State>(
    memory: &'workspace ScopedMemory<'_, A>,
    count: u64,
    element_size: u64,
    release_diagnostic: &'static str,
    state: &mut State,
    select: fn(&mut State, ScratchReservationError<A::Error>),
    check: fn(&mut State) -> ControlFlow<()>,
) -> Result<ScopedSourceScratchReceipt<'workspace>, ScratchRefusal> {
    reserve_with(
        memory,
        count,
        element_size,
        state,
        select,
        check,
        |payload, transfer| {
            if let Some(receipt) = payload.borrow_source_debit() {
                Ok(receipt)
            } else {
                retain_owned(memory, payload, release_diagnostic, transfer).map(Into::into)
            }
        },
    )
}

type TransferState<'state, State, Error> = (
    (
        &'state mut State,
        fn(&mut State, ScratchReservationError<Error>),
    ),
    fn(&mut State) -> ControlFlow<()>,
);

fn reserve_with<'workspace, 'resources, A: ResourceAdmission + ?Sized, State, Receipt>(
    memory: &'workspace ScopedMemory<'resources, A>,
    count: u64,
    element_size: u64,
    state: &mut State,
    select: fn(&mut State, ScratchReservationError<A::Error>),
    check: fn(&mut State) -> ControlFlow<()>,
    transfer_receipt: impl FnOnce(
        &mut MemoryReservation<'workspace, 'resources, A>,
        &mut TransferState<'_, State, A::Error>,
    ) -> Result<Receipt, ScratchRefusal>,
) -> Result<Receipt, ScratchRefusal> {
    if check(state).is_break() {
        return Err(ScratchRefusal);
    }
    let bootstrap = match bootstrap_bytes::<A, State, Receipt>().and_then(|bytes| {
        precision_wire_model::checked_workspace_size(bytes, &[size_of_val(&transfer_receipt)])
    }) {
        Ok(bytes) => bytes,
        Err(source) => {
            select(state, ScratchReservationError::Projection(source));
            return Err(ScratchRefusal);
        }
    };
    let mut selection = (state, select);
    let frame = memory
        .reserve_with_failure(bootstrap, &mut selection, admission::<State, A::Error>)
        .ok_or(ScratchRefusal)?;
    if check(selection.0).is_break() {
        return Err(ScratchRefusal);
    }
    let payload_bytes = match memory.checked_product(count, element_size) {
        Ok(bytes) => bytes,
        Err(source) => {
            (selection.1)(selection.0, ScratchReservationError::Admission(source));
            return Err(ScratchRefusal);
        }
    };
    if check(selection.0).is_break() {
        return Err(ScratchRefusal);
    }
    let mut payload = memory
        .reserve_source_scratch_with_failure(
            payload_bytes,
            &mut selection,
            admission::<State, A::Error>,
        )
        .ok_or(ScratchRefusal)?;
    if check(selection.0).is_break() {
        return Err(ScratchRefusal);
    }
    let mut transfer = (selection, check);
    let receipt = transfer_receipt(&mut payload, &mut transfer)?;
    if checkpoint(&mut transfer).is_break() {
        return Err(ScratchRefusal);
    }
    drop(frame);
    if checkpoint(&mut transfer).is_break() {
        return Err(ScratchRefusal);
    }
    Ok(receipt)
}

fn retain_owned<A: ResourceAdmission + ?Sized, State>(
    memory: &ScopedMemory<'_, A>,
    payload: &mut MemoryReservation<'_, '_, A>,
    release_diagnostic: &'static str,
    transfer: &mut TransferState<'_, State, A::Error>,
) -> Result<SourceScratchReceipt, ScratchRefusal> {
    // The borrowed receipt never constructs an independent allocation or detached owner.
    let check = transfer.1;
    let selection = &mut transfer.0;
    let workspace = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Layout>(),
                size_of::<Result<(Layout, usize), std::alloc::LayoutError>>(),
                size_of::<Option<(Layout, usize)>>(),
                size_of::<Option<u64>>(),
                size_of::<Result<u64, std::num::TryFromIntError>>(),
                size_of::<&'static str>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<Option<MemoryReservation<'_, '_, A>>>(),
                size_of::<Result<UniqueArc<ScratchReservationBacking>, triomphe::AllocError>>(),
                size_of::<UniqueArc<ScratchReservationBacking>>(),
                size_of::<ScratchReservationBacking>(),
                size_of::<MemoryDetachError<A::Error>>(),
                2 * size_of::<Option<precision_resource_bounds::DetachedMemoryReservation>>(),
                size_of::<Arc<dyn Any + Send + Sync>>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        )
    }
    .map_err(|source| {
        (selection.1)(selection.0, ScratchReservationError::Projection(source));
        ScratchRefusal
    })?;
    let _workspace = memory
        .reserve_with_failure(workspace, selection, admission::<State, A::Error>)
        .ok_or(ScratchRefusal)?;
    if check(selection.0).is_break() {
        return Err(ScratchRefusal);
    }
    let Some(control_bytes) = receipt_control_bytes() else {
        (transfer.0.1)(transfer.0.0, ScratchReservationError::Layout);
        return Err(ScratchRefusal);
    };
    let mut control = memory
        .reserve_with_failure(control_bytes, selection, admission::<State, A::Error>)
        .ok_or(ScratchRefusal)?;
    if check(selection.0).is_break() {
        return Err(ScratchRefusal);
    }
    let mut backing = match UniqueArc::try_new(ScratchReservationBacking {
        payload: None,
        control: None,
        release_diagnostic,
    }) {
        Ok(backing) => backing,
        Err(source) => {
            (selection.1)(selection.0, ScratchReservationError::Allocation(source));
            return Err(ScratchRefusal);
        }
    };
    if check(selection.0).is_break() {
        return Err(ScratchRefusal);
    }
    let detached_payload = payload
        .detach_with_failure(
            transfer,
            detached::<State, A::Error>,
            checkpoint::<State, A::Error>,
        )
        .ok_or(ScratchRefusal)?;
    if check(transfer.0.0).is_break() {
        return Err(ScratchRefusal);
    }
    let detached_control = control
        .detach_with_failure(
            transfer,
            detached::<State, A::Error>,
            checkpoint::<State, A::Error>,
        )
        .ok_or(ScratchRefusal)?;
    backing.payload = Some(detached_payload);
    backing.control = Some(detached_control);
    let owner = backing
        .shareable()
        .unsize(Coercion!(to dyn Any + Send + Sync));
    Ok(SourceScratchReceipt::owned(owner, retire))
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn local_scratch_retires_only_the_admission_attempt_before_resume() {
        type Selection = Option<ScratchReservationError<ResourceBoundError>>;

        const PAYLOAD: u64 = 48;
        const SIBLING: u64 = 32;
        let admission = local_admission_bytes::<ResourceBounds, Selection>().unwrap();
        let retained = precision_wire_model::checked_workspace_size(
            PAYLOAD,
            &[
                size_of::<&ScopedMemory<'_, ResourceBounds>>(),
                size_of::<&mut dyn FnMut()>(),
                size_of::<Option<MemoryReservation<'_, '_, ResourceBounds>>>(),
            ],
        )
        .unwrap();
        let peak = SIBLING + retained + admission;

        for limit in [peak - 1, peak] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(SIBLING).unwrap();
            let visited = Cell::new(false);
            let mut selected: Selection = None;
            let result = with_local(
                &memory,
                PAYLOAD,
                &mut selected,
                |selected, source| *selected = Some(source),
                &mut || {
                    assert_eq!(memory.retained_bytes(), SIBLING + retained);
                    visited.set(true);
                },
            );
            if limit == peak {
                assert!(result.is_ok());
                assert!(visited.get());
                assert!(selected.is_none());
                let unwind = catch_unwind(AssertUnwindSafe(|| {
                    with_local(
                        &memory,
                        PAYLOAD,
                        &mut selected,
                        |selected, source| *selected = Some(source),
                        &mut || {
                            assert_eq!(memory.retained_bytes(), SIBLING + retained);
                            panic!("abandon the local scratch continuation");
                        },
                    )
                    .unwrap();
                }));
                assert!(unwind.is_err());
                assert!(selected.is_none());
            } else {
                assert!(result.is_err());
                assert!(!visited.get());
                assert!(matches!(selected, Some(ScratchReservationError::Admission(
                    ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: refused, attempted }
                )) if refused == limit && attempted == peak));
            }
            assert_eq!(memory.retained_bytes(), SIBLING);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn local_admission_and_delivery_share_only_sequential_workspace() {
        type Selection = Option<ScratchReservationError<ResourceBoundError>>;

        const RESIDENT: u64 = 48;
        const SIBLING: u64 = 32;
        let admission = local_admission_bytes::<ResourceBounds, Selection>().unwrap();
        let retained = precision_wire_model::checked_workspace_size(
            RESIDENT,
            &[
                size_of::<&ScopedMemory<'_, ResourceBounds>>(),
                size_of::<&mut dyn FnMut()>(),
                size_of::<Option<MemoryReservation<'_, '_, ResourceBounds>>>(),
            ],
        )
        .unwrap();
        for delivery in [admission / 2, admission * 2] {
            let peak = SIBLING + retained + admission.max(delivery);
            for limit in [peak - 1, peak] {
                let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
                let memory = ScopedMemory::new(&bounds);
                let sibling = memory.reserve(SIBLING).unwrap();
                let mut selected: Selection = None;
                let mut visits = 0;
                let result = with_local_phases(
                    &memory,
                    RESIDENT,
                    delivery,
                    &mut selected,
                    |reply, source| *reply = Some(source),
                    &mut || {
                        assert_eq!(memory.retained_bytes(), SIBLING + retained + delivery);
                        visits += 1;
                    },
                );
                if limit == peak {
                    assert_eq!(result, Ok(()));
                    assert_eq!(visits, 1);
                    assert!(selected.is_none());
                } else {
                    assert!(result.is_err());
                    assert_eq!(visits, 0);
                    assert!(matches!(selected, Some(ScratchReservationError::Admission(
                        ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: refused, attempted }
                    )) if refused == limit && attempted == peak));
                }
                assert_eq!(memory.retained_bytes(), SIBLING);
                drop(sibling);
                assert_eq!(memory.retained_bytes(), 0);
            }
        }
    }

    #[test]
    fn prepared_delivery_retires_only_its_bytes_in_the_original_local_scope() {
        type Selection = Option<ScratchReservationError<ResourceBoundError>>;

        const SIBLING: u64 = 32;
        const RESIDENT: u64 = 64;
        const PREPARATION: u64 = 16;
        let admission = local_admission_bytes::<ResourceBounds, Selection>().unwrap();
        let retained = precision_wire_model::checked_workspace_size(
            RESIDENT + PREPARATION,
            &[
                size_of::<&ScopedMemory<'_, ResourceBounds>>(),
                size_of::<&mut dyn FnMut(Option<&mut dyn precision_wire_model::LocalScratchFrame>)>(
                ),
                size_of::<Option<MemoryReservation<'_, '_, ResourceBounds>>>(),
            ],
        )
        .unwrap();
        let peak = SIBLING + retained + admission;
        let bounds = ResourceBounds::builder().pass_memory_bytes(peak).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(SIBLING).unwrap();
        let mut selected: Selection = None;
        let mut effects = 0;

        with_prepared_local(
            &memory,
            RESIDENT + PREPARATION,
            &mut selected,
            |selected, source| *selected = Some(source),
            &mut |frame| {
                assert_eq!(memory.retained_bytes(), SIBLING + retained);
                frame.unwrap().retire_preparation(PREPARATION);
                assert_eq!(memory.retained_bytes(), SIBLING + retained - PREPARATION);
                effects += 1;
            },
        )
        .unwrap();

        assert_eq!(effects, 1);
        assert!(selected.is_none());
        assert_eq!(memory.retained_bytes(), SIBLING);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
