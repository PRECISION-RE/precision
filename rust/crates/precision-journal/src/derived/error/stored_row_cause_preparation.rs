use std::ops::ControlFlow;
use std::{alloc::Layout, error::Error};

use precision_resource_bounds::{DetachedMemoryReservation, ResourceAdmission, ScopedMemory};
use triomphe::{Arc, UniqueArc};
use unsize::{CoerceUnsize, Coercion};

use super::stored_row_cause::{StoredRowCause, StoredRowCauseBacking};
use super::stored_row_cause_holder::StoredRowCauseHolder;
use super::stored_row_cause_preparation_error::StoredRowCausePreparationError;
use super::stored_row_diagnostic::StoredRowDiagnostic;

type PreparationSelection<'state, State, Admission> = (
    &'state mut State,
    fn(&mut State, StoredRowCausePreparationError<Admission>),
);
type DetachSelection<'state, State, Admission> = (
    PreparationSelection<'state, State, Admission>,
    fn(&mut State) -> ControlFlow<()>,
);

/// Empty backing and original-account custody prepared before model work.
pub(crate) struct StoredRowCausePreparation<E> {
    prepared: Option<(
        UniqueArc<StoredRowCauseHolder<E>>,
        UniqueArc<StoredRowCauseBacking>,
    )>,
}

impl<E> Drop for StoredRowCausePreparation<E> {
    fn drop(&mut self) {
        if let Some((payload, owner)) = self.prepared.take() {
            // Cancellation releases both allocations before returning the
            // prepared debit to the original shared workspace.
            drop(payload);
            drop(UniqueArc::into_inner(owner));
        }
    }
}

impl<E: Error + Send + Sync + 'static> StoredRowCausePreparation<E> {
    pub(crate) fn bootstrap_bytes<A: ResourceAdmission + ?Sized>()
    -> Result<u64, precision_wire_model::ProjectionError> {
        // TODO: Admit the actual selection, checkpoint, promotion and return carriers.
        const {
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<&ScopedMemory<'_, A>>(),
                    size_of::<Result<u64, precision_wire_model::ProjectionError>>(),
                    size_of::<u64>(),
                    size_of::<Layout>(),
                    size_of::<Option<Layout>>(),
                    size_of::<Option<usize>>(),
                    size_of::<
                        Result<precision_resource_bounds::MemoryReservation<'_, '_, A>, A::Error>,
                    >(),
                    size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
                    size_of::<Result<UniqueArc<StoredRowCauseHolder<E>>, triomphe::AllocError>>(),
                    size_of::<UniqueArc<StoredRowCauseHolder<E>>>(),
                    size_of::<precision_wire_model::SourceDiagnosticTraversal<E>>(),
                    size_of::<Result<UniqueArc<StoredRowCauseBacking>, triomphe::AllocError>>(),
                    size_of::<UniqueArc<StoredRowCauseBacking>>(),
                    size_of::<
                        Result<
                            DetachedMemoryReservation,
                            precision_resource_bounds::MemoryDetachError<A::Error>,
                        >,
                    >(),
                    size_of::<DetachedMemoryReservation>(),
                    size_of::<Result<Self, StoredRowCausePreparationError<A::Error>>>(),
                    size_of::<Result<Self, StoredRowCausePreparationError<A::Error>>>(),
                    size_of::<Self>(),
                ],
            )
        }
    }

    /// The caller admits the attempt, result, and receiving storage before this operation.
    pub(crate) fn new_with_failure<A: ResourceAdmission + ?Sized, State>(
        memory: &ScopedMemory<'_, A>,
        traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
        state: &mut State,
        select: fn(&mut State, StoredRowCausePreparationError<A::Error>),
        checkpoint: fn(&mut State) -> ControlFlow<()>,
    ) -> Option<Self> {
        fn admission<State, E: Error + 'static>(
            state: &mut PreparationSelection<'_, State, E>,
            error: E,
        ) {
            (state.1)(state.0, StoredRowCausePreparationError::Admission(error));
        }
        fn detach<State, E: Error + 'static>(
            state: &mut PreparationSelection<'_, State, E>,
            error: precision_resource_bounds::MemoryDetachError<E>,
        ) {
            (state.1)(state.0, StoredRowCausePreparationError::Detach(error));
        }
        fn checkpoint_selection<State, E: Error + 'static>(
            state: &mut DetachSelection<'_, State, E>,
        ) -> ControlFlow<()> {
            (state.1)(state.0.0)
        }
        fn detach_selection<State, E: Error + 'static>(
            state: &mut DetachSelection<'_, State, E>,
            error: precision_resource_bounds::MemoryDetachError<E>,
        ) {
            detach(&mut state.0, error);
        }

        if checkpoint(state).is_break() {
            return None;
        }
        let Some(bytes) =
            super::shared_allocation_size::<StoredRowCauseHolder<E>>().and_then(|payload| {
                super::shared_allocation_size::<StoredRowCauseBacking>()?.checked_add(payload)
            })
        else {
            select(state, StoredRowCausePreparationError::Layout);
            return None;
        };
        let mut selection = (state, select);
        let mut reservation =
            memory.reserve_with_failure(bytes, &mut selection, admission::<State, A::Error>)?;
        if checkpoint(selection.0).is_break() {
            return None;
        }
        let payload = match UniqueArc::try_new(StoredRowCauseHolder {
            value: None,
            traversal,
        }) {
            Ok(payload) => payload,
            Err(error) => {
                (selection.1)(
                    selection.0,
                    StoredRowCausePreparationError::Allocation(error),
                );
                return None;
            }
        };
        if checkpoint(selection.0).is_break() {
            return None;
        }
        let mut owner = match UniqueArc::try_new(StoredRowCauseBacking {
            payload: None,
            custody: None,
        }) {
            Ok(owner) => owner,
            Err(error) => {
                (selection.1)(
                    selection.0,
                    StoredRowCausePreparationError::Allocation(error),
                );
                return None;
            }
        };
        if checkpoint(selection.0).is_break() {
            return None;
        }
        let mut detach_state = (selection, checkpoint);
        let custody = reservation.detach_with_failure(
            &mut detach_state,
            detach_selection::<State, A::Error>,
            checkpoint_selection::<State, A::Error>,
        )?;
        let selection = detach_state.0;
        owner.custody = Some(custody);
        let prepared = Self {
            prepared: Some((payload, owner)),
        };
        if checkpoint(selection.0).is_break() {
            return None;
        }
        Some(prepared)
    }

    #[cfg(test)]
    pub(crate) fn new<A: ResourceAdmission + ?Sized>(
        memory: &ScopedMemory<'_, A>,
        traversal: precision_wire_model::SourceDiagnosticTraversal<E>,
    ) -> Result<Self, StoredRowCausePreparationError<A::Error>> {
        let mut failure = None;
        match Self::new_with_failure(
            memory,
            traversal,
            &mut failure,
            |slot, error| *slot = Some(error),
            |_| ControlFlow::Continue(()),
        ) {
            Some(prepared) => Ok(prepared),
            None => Err(failure.expect("stored-row cause preparation failure")),
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "Every constructed preparation owns both blocks and this method consumes it"
    )]
    pub(crate) fn retain(mut self, error: E) -> StoredRowCause {
        let (mut payload, owner) = self
            .prepared
            .take()
            .expect("a live preparation still owns both blocks");
        payload.value = Some(error);
        let payload: Arc<dyn StoredRowDiagnostic> = payload
            .shareable()
            .unsize(Coercion!(to dyn StoredRowDiagnostic));
        StoredRowCause::from_prepared(owner, payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt;
    use std::sync::{
        Arc as StdArc,
        atomic::{AtomicUsize, Ordering},
    };

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the diagnostic visitor type returns a result"
    )]
    fn visit_original(
        _: &mut Original,
        _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        Ok(ControlFlow::Continue(()))
    }

    #[derive(Debug)]
    struct Original(StdArc<AtomicUsize>);
    impl fmt::Display for Original {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("original cause")
        }
    }
    impl Error for Original {}
    impl Drop for Original {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn shared_cause_retains_original_and_releases_its_account_after_last_owner() {
        let drops = StdArc::new(AtomicUsize::new(0));
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let bootstrap = memory
            .reserve(
                StoredRowCausePreparation::<Original>::bootstrap_bytes::<
                    precision_resource_bounds::ResourceBounds,
                >()
                .unwrap(),
            )
            .unwrap();
        let prepared = StoredRowCausePreparation::<Original>::new(&memory, visit_original).unwrap();
        drop(bootstrap);
        let mut cause = prepared.retain(Original(StdArc::clone(&drops)));
        let original = cause.source().unwrap().downcast_ref::<Original>().unwrap();
        let identity = std::ptr::from_ref(original);
        let mut alias = None;
        let allocation = allocation_counter::measure(|| alias = Some(cause.clone()));
        assert_eq!(allocation.count_total, 0);
        let mut alias = alias.unwrap();
        assert_eq!(
            std::ptr::from_ref(alias.source().unwrap().downcast_ref::<Original>().unwrap()),
            identity
        );
        assert!(matches!(
            cause.visit_diagnostics(&mut |_| panic!("the fixture has no nested owner")),
            Err(precision_wire_model::SourceDiagnosticFinalizationError::SharedOwner)
        ));
        assert!(memory.retained_bytes() > 0);
        drop(cause);
        assert!(matches!(
            alias.visit_diagnostics(&mut |_| panic!("the fixture has no nested owner")),
            Ok(ControlFlow::Continue(()))
        ));
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(alias);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn prepared_cause_is_discardable_before_model_work() {
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let bootstrap = memory
            .reserve(
                StoredRowCausePreparation::<Original>::bootstrap_bytes::<
                    precision_resource_bounds::ResourceBounds,
                >()
                .unwrap(),
            )
            .unwrap();
        let prepared = StoredRowCausePreparation::<Original>::new(&memory, visit_original).unwrap();
        drop(bootstrap);
        drop(prepared);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn stored_cause_traverses_both_original_element_owners_before_erasure() {
        use precision_claims::Element;
        use precision_wire_model::SourceModel;
        use std::convert::Infallible;

        type ElementError = <Element as SourceModel>::Error;
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let bootstrap = memory
            .reserve(
                StoredRowCausePreparation::<ElementError>::bootstrap_bytes::<
                    precision_resource_bounds::ResourceBounds,
                >()
                .unwrap(),
            )
            .unwrap();
        let prepared = StoredRowCausePreparation::<ElementError>::new(
            &memory,
            Element::visit_source_failure_diagnostics,
        )
        .unwrap();
        drop(bootstrap);
        let document = precision_project_format::SourceDocument::parse(b"null", &memory).unwrap();
        let result =
            document.with_model::<Element, Infallible>(&mut |_| panic!("null is not an element"));
        let Err(precision_project_format::ModelSourceError::Domain { source }) = result else {
            panic!("both model refusals are required")
        };
        let mut cause = prepared.retain(source);
        let mut leases = [None, None];
        let mut count = 0;
        assert!(matches!(
            cause.visit_diagnostics(&mut |lease| {
                leases[count] = Some(lease);
                count += 1;
                Ok(ControlFlow::Continue(()))
            }),
            Ok(ControlFlow::Continue(()))
        ));
        assert_eq!(count, 2);
        drop(cause);
        assert!(memory.retained_bytes() > 0);
        drop(leases);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn stopped_preparation_releases_backing_without_selecting_an_error() {
        fn select(
            state: &mut (usize, bool),
            _: StoredRowCausePreparationError<precision_resource_bounds::ResourceBoundError>,
        ) {
            state.1 = true;
        }
        fn checkpoint(state: &mut (usize, bool)) -> ControlFlow<()> {
            state.0 += 1;
            if state.0 == 1 {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(())
            }
        }

        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(4).unwrap();
        let bootstrap = memory
            .reserve(
                StoredRowCausePreparation::<Original>::bootstrap_bytes::<
                    precision_resource_bounds::ResourceBounds,
                >()
                .unwrap(),
            )
            .unwrap();
        let mut state = (0, false);
        assert!(
            StoredRowCausePreparation::<Original>::new_with_failure(
                &memory,
                visit_original,
                &mut state,
                select,
                checkpoint
            )
            .is_none()
        );
        assert_eq!(state, (2, false));
        drop(bootstrap);
        assert_eq!(memory.retained_bytes(), 4);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn prior_stop_prevents_preparation_admission_and_allocation() {
        fn select(
            selected: &mut bool,
            _: StoredRowCausePreparationError<precision_resource_bounds::ResourceBoundError>,
        ) {
            *selected = true;
        }
        fn stopped(_: &mut bool) -> ControlFlow<()> {
            ControlFlow::Break(())
        }

        let bounds = precision_resource_bounds::ResourceBounds::builder()
            .pass_memory_bytes(0)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let mut selected = false;
        let mut prepared = None;
        let allocation = allocation_counter::measure(|| {
            prepared = StoredRowCausePreparation::<Original>::new_with_failure(
                &memory,
                visit_original,
                &mut selected,
                select,
                stopped,
            );
        });
        assert!(prepared.is_none());
        assert!(!selected);
        assert_eq!(allocation.count_total, 0);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn cause_survives_workspace_and_releases_on_another_thread() {
        let drops = StdArc::new(AtomicUsize::new(0));
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let cause = {
            let memory = ScopedMemory::new(&bounds);
            let bootstrap = memory
                .reserve(
                    StoredRowCausePreparation::<Original>::bootstrap_bytes::<
                        precision_resource_bounds::ResourceBounds,
                    >()
                    .unwrap(),
                )
                .unwrap();
            let prepared =
                StoredRowCausePreparation::<Original>::new(&memory, visit_original).unwrap();
            drop(bootstrap);
            prepared.retain(Original(StdArc::clone(&drops)))
        };
        std::thread::spawn(move || {
            assert!(cause.source().unwrap().is::<Original>());
            drop(cause);
        })
        .join()
        .unwrap();
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }
}
