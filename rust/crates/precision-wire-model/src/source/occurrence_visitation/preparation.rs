use std::{convert::Infallible, error::Error, ops::ControlFlow};

use super::local_delivery::LocalDelivery;
use crate::{
    CollectionSourceError, ObjectModelError, Projection, ProjectionError, ScratchGrant,
    SourceContext, TypedFailureCapture,
};

/// One reply is live in each phase of indexed error publication.
pub(super) fn publication_bytes<Domain: Error + 'static>() -> usize {
    type MemberReply<D> = Result<ControlFlow<()>, D>;
    size_of::<MemberReply<Domain>>()
        .max(size_of::<(Domain, Result<bool, ProjectionError>)>())
        .max(size_of::<ObjectModelError<Domain>>())
        + size_of::<MemberReply<Infallible>>()
}

pub(super) fn visit_locally<State, Domain: Error + 'static, Produce>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    state: &mut State,
    occurrence_bytes: usize,
    produce: Produce,
    finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
    failure: fn(&mut State, ObjectModelError<Domain>),
) -> Result<Projection, ObjectModelError<Domain>>
where
    Produce: FnOnce(&LocalDelivery<'_, '_, State, Domain>, &mut State) -> ControlFlow<()>,
{
    visit_locally_projected(
        context,
        capture,
        state,
        occurrence_bytes,
        produce,
        finish,
        failure,
    )
    .map_err(|source| ObjectModelError::Members(CollectionSourceError::Producer(source)))
}

pub(super) fn visit_locally_projected<State, Domain: Error + 'static, Produce>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    state: &mut State,
    occurrence_bytes: usize,
    produce: Produce,
    finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
    failure: fn(&mut State, ObjectModelError<Domain>),
) -> Result<Projection, ProjectionError>
where
    Produce: FnOnce(&LocalDelivery<'_, '_, State, Domain>, &mut State) -> ControlFlow<()>,
{
    type Finished<D> = Result<Projection, ObjectModelError<D>>;
    type Transferred = Result<ControlFlow<(), Projection>, ProjectionError>;
    // While the source is producing, a member returns through the indexed
    // reporter. The producer itself can't return its completion until the
    // member and its delivery have both retired.
    // The original domain cause remains live while the capture selects
    // precedence, before it moves into the indexed error.
    let publishing = publication_bytes::<Domain>();
    let producing = crate::checked_workspace_size(
        0,
        &[
            size_of::<Produce>(),
            size_of::<crate::traversal::root_scope::OccurrenceScope>(),
            occurrence_bytes,
            publishing,
        ],
    )?;
    // Finishing consumes the raw visitation verdict while mapping it to the
    // indexed verdict. The source callback and occurrence no longer exist.
    let finishing = crate::checked_workspace_size(
        0,
        &[
            size_of::<Result<Projection, crate::ProjectionVisitError<Infallible>>>(),
            size_of::<Finished<Domain>>(),
            size_of::<ControlFlow<()>>(),
        ],
    )?;
    let operation = crate::checked_workspace_size(
        producing.max(finishing),
        &[
            size_of::<LocalDelivery<'_, '_, State, Domain>>(),
            size_of::<&mut State>(),
            size_of::<fn(&mut State) -> Finished<Domain>>(),
        ],
    )?;
    let bytes = crate::checked_workspace_size(
        operation.max(size_of::<Transferred>() as u64),
        &[context.local_scratch_guard_bytes()],
    )?;
    let visited = context.with_local_scratch(
        bytes,
        || {
            if context
                .require_local_source_checkpoint()
                .map_err(crate::traversal::root_scope::record_fault)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let delivery = LocalDelivery::new(context, capture, failure);
            let produced = produce(&delivery, state);
            Ok(delivery.finish(state, produced, finish))
        },
        std::convert::identity,
    )?;
    Ok(match visited {
        ControlFlow::Continue(projected) => projected,
        ControlFlow::Break(()) => Projection::Stopped,
    })
}

pub(super) fn preparation_bytes<Preparation, State, Domain: Error + 'static>(
    arguments: usize,
) -> usize {
    type Reply<D> = Result<Projection, ObjectModelError<D>>;
    type Stop = Result<ControlFlow<()>, ProjectionError>;
    let admission = size_of::<(Result<ScratchGrant<'_>, crate::ScratchRefusal>, Stop)>()
        .max(size_of::<
            Result<ControlFlow<(), ScratchGrant<'_>>, ObjectModelError<Domain>>,
        >())
        .max(size_of::<
            Result<ControlFlow<(), Preparation>, ObjectModelError<Domain>>,
        >());
    let entering =
        admission.saturating_add(size_of::<(&SourceContext<'_>, &TypedFailureCapture, usize)>());
    let selecting = size_of::<(Reply<Domain>, bool)>().max(size_of::<(
        ObjectModelError<Domain>,
        Result<bool, ProjectionError>,
    )>());
    let delivering = size_of::<Preparation>()
        .saturating_add(size_of::<(
            &mut State,
            fn(&mut State) -> Reply<Domain>,
            fn(&mut State, ObjectModelError<Domain>),
        )>())
        .saturating_add(selecting);
    // The construction reply becomes the live preparation. The invocation
    // consumes its model reply while transferring the selected cause.
    size_of::<State>()
        .saturating_add(arguments)
        .saturating_add(entering.max(delivering))
}

pub(super) fn finish_invocation<State, Domain: Error + 'static>(
    capture: &TypedFailureCapture,
    state: &mut State,
    outcome: Result<Projection, ObjectModelError<Domain>>,
    finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
    failure: fn(&mut State, ObjectModelError<Domain>),
) -> Projection {
    let (outcome, source_selected) = match outcome {
        Ok(Projection::Completed) => match crate::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => (finish(state), false),
            Ok(ControlFlow::Break(())) => (Ok(Projection::Stopped), false),
            Err(source) => (
                Err(ObjectModelError::Members(CollectionSourceError::Producer(
                    source,
                ))),
                false,
            ),
        },
        Err(source) => (Err(source), true),
        Ok(Projection::Stopped) => (Ok(Projection::Stopped), false),
    };
    match outcome {
        Ok(Projection::Completed) => match crate::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => Projection::Completed,
            Ok(ControlFlow::Break(())) => Projection::Stopped,
            Err(source) => {
                failure(
                    state,
                    ObjectModelError::Members(CollectionSourceError::Producer(source)),
                );
                Projection::Stopped
            }
        },
        Ok(Projection::Stopped) => match crate::projection_checkpoint() {
            Err(source) => {
                failure(
                    state,
                    ObjectModelError::Members(CollectionSourceError::Producer(source)),
                );
                Projection::Stopped
            }
            Ok(_) => Projection::Stopped,
        },
        Err(source) => {
            let selected = if source_selected && capture.owns_stop() {
                Some(source)
            } else {
                match capture.capture() {
                    Ok(true) => Some(source),
                    Ok(false) => None,
                    Err(protocol) => Some(preserve_protocol(source, protocol)),
                }
            };
            if let Some(source) = selected {
                failure(state, source);
            }
            Projection::Stopped
        }
    }
}

fn preserve_protocol<Domain: Error + 'static>(
    source: ObjectModelError<Domain>,
    protocol: ProjectionError,
) -> ObjectModelError<Domain> {
    let same = match &source {
        ObjectModelError::Members(
            CollectionSourceError::Projection { source, .. }
            | CollectionSourceError::Producer(source),
        ) => *source == protocol,
        _ => false,
    };
    if same {
        source
    } else {
        drop(source);
        ObjectModelError::Members(CollectionSourceError::Producer(protocol))
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, convert::Infallible};

    use super::*;
    use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

    #[derive(Debug, Default)]
    struct StopsAtAdmission {
        live: Cell<u64>,
        stopped: Cell<bool>,
    }

    impl ScratchAccount for StopsAtAdmission {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(if self.stopped.get() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            })
        }

        fn reserve(
            &self,
            count: u64,
            element_size: u64,
        ) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.live.set(count * element_size);
            self.stopped.set(true);
            Ok(SourceScratchReceipt::raw())
        }

        fn release(&self, _: ReleaseToken, count: u64, element_size: u64) {
            self.live.set(self.live.get() - count * element_size);
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[test]
    fn local_delivery_publishes_the_indexed_failure_before_the_producer_resumes() {
        let account = StopsAtAdmission::default();
        let context = SourceContext::charged(&account);
        let outcome = crate::with_typed_failure_scope(|capture| {
            let mut received = None;
            let delivery = LocalDelivery::new(
                &context,
                capture,
                |received: &mut Option<ObjectModelError<std::io::Error>>, source| {
                    assert!(received.replace(source).is_none());
                },
            );
            assert!(
                delivery
                    .deliver(&mut received, |indexed, _| {
                        indexed.visit(|| Ok(ControlFlow::Continue(())))
                    })
                    .is_continue()
            );
            assert!(
                delivery
                    .deliver(&mut received, |indexed, _| {
                        indexed.visit(|| Err(std::io::Error::from(std::io::ErrorKind::Interrupted)))
                    })
                    .is_break()
            );
            assert!(matches!(
                received.as_ref(),
                Some(ObjectModelError::Members(CollectionSourceError::Element { index: 1, source }))
                    if source.kind() == std::io::ErrorKind::Interrupted
            ));
            assert!(
                delivery
                    .deliver(&mut received, |_, _| {
                        panic!("the producer resumed after the original indexed failure")
                    })
                    .is_break()
            );
            assert_eq!(
                delivery.finish(&mut received, ControlFlow::Continue(()), |_| {
                    panic!("the finish callback started after the original indexed failure")
                }),
                Projection::Stopped
            );
            Err::<(), _>(received.expect("the original indexed failure stays in the receiver"))
        });
        assert!(matches!(
            outcome,
            Err(crate::TypedFailureBoundaryError::Operation(
                ObjectModelError::Members(CollectionSourceError::Element { index: 1, .. })
            )),
        ));
    }

    #[test]
    fn local_stop_during_admission_precedes_provider_enumeration() {
        let account = StopsAtAdmission::default();
        let context = SourceContext::charged(&account);
        let outcome = crate::with_typed_failure_scope(|capture| {
            visit_locally::<(), Infallible, _>(
                &context,
                capture,
                &mut (),
                0,
                |_, ()| panic!("the provider starts after the original account has stopped"),
                |()| panic!("the finish callback must observe the original stop"),
                |(), _| panic!("a checkpoint stop has no domain refusal"),
            )
        });
        assert!(matches!(outcome, Ok(Projection::Stopped)));
        assert!(account.stopped.get());
        assert_eq!(account.live.get(), 0);
    }

    #[test]
    fn protocol_selection_keeps_the_original_occurrence_or_prior_cause() {
        let indexed = ObjectModelError::<Infallible>::Members(CollectionSourceError::Projection {
            index: 7,
            source: ProjectionError::ZeroRoot,
        });
        assert!(matches!(
            preserve_protocol(indexed, ProjectionError::ZeroRoot),
            ObjectModelError::Members(CollectionSourceError::Projection {
                index: 7,
                source: ProjectionError::ZeroRoot
            })
        ));
        let later = ObjectModelError::<Infallible>::Members(CollectionSourceError::Producer(
            ProjectionError::RepeatedRoot,
        ));
        assert!(matches!(
            preserve_protocol(later, ProjectionError::ZeroRoot),
            ObjectModelError::Members(CollectionSourceError::Producer(ProjectionError::ZeroRoot))
        ));
    }
}
