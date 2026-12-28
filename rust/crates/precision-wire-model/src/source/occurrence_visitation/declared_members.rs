use std::{error::Error, ops::ControlFlow};

use super::preparation::finish_invocation;
use crate::traversal::root_scope::{pending_fault, record_fault, with_occurrence};
use crate::traversal::visitation_protocol::VisitationState;
use crate::{
    CollectionSourceError, ObjectModelError, Projection, ProjectionError, ProjectionVisitError,
    ScratchGrant, SourceContext, SourceMemberResume, SourceObject, SourceOccurrence,
    SourcePosition, TypedFailureCapture, WireText,
};

/// The result of matching a source member to a named declaration.
#[derive(Debug, Clone, Copy)]
pub enum DeclaredSourceMember {
    /// Index in the declaration's field names.
    Known(usize),
    /// An unknown name with its complete decoded length.
    Unknown(usize),
}

type Selected = (DeclaredSourceMember, SourcePosition, SourceMemberResume);
type Selection<Domain> = Result<ControlFlow<()>, CollectionSourceError<Domain>>;

/// Bytes a walk over declared members keeps from its first selection to its completion.
fn declared_members_resident<State, Domain: Error + 'static>() -> Result<u64, ProjectionError> {
    crate::checked_workspace_size(
        0,
        &[
            size_of::<&mut State>(),
            size_of::<(
                &SourceContext<'_>,
                &TypedFailureCapture,
                &SourceObject<'_>,
                &[&str],
            )>(),
            size_of::<
                fn(
                    &mut State,
                    DeclaredSourceMember,
                    SourceOccurrence<'_>,
                ) -> Result<ControlFlow<()>, Domain>,
            >(),
            size_of::<fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>>(),
            size_of::<fn(&mut State, ObjectModelError<Domain>)>(),
            size_of::<fn(ProjectionError) -> Domain>(),
            size_of::<Option<SourceMemberResume>>(),
            size_of::<Option<Selected>>(),
            size_of::<ScratchGrant<'_>>(),
            size_of::<usize>(),
        ],
    )
}

/// The error of the member at `index`: the protocol fault that came first, or the refusal of its conversion.
fn member_failure<Domain: Error + 'static>(
    index: usize,
    source: Domain,
) -> ObjectModelError<Domain> {
    let error = match pending_fault() {
        Some(protocol) => {
            drop(source);
            CollectionSourceError::Projection {
                index,
                source: protocol,
            }
        }
        None => CollectionSourceError::Element { index, source },
    };
    ObjectModelError::Members(error)
}

/// The first member selected on a frame that the caller already holds.
fn select_first<Domain: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    object: &SourceObject<'_>,
    names: &[&str],
    name_failure: fn(ProjectionError) -> Domain,
) -> (Option<Selected>, Selection<Domain>) {
    let mut selected = None;
    let first = select_admitted_member(
        context,
        capture,
        object,
        names,
        None,
        0,
        name_failure,
        &mut selected,
    );
    (selected, first)
}

/// Validates named members in input order, releasing each provider step before validation.
///
/// The object must support independent member steps. The enclosing model admits the state
/// and callbacks before entering this operation.
///
/// # Errors
/// Original indexed conversion, provider or workspace refusal.
#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
pub fn visit_declared_members<'source, State, Domain: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    object: &'source SourceObject<'source>,
    state: &mut State,
    names: &[&str],
    visit: fn(
        &mut State,
        DeclaredSourceMember,
        SourceOccurrence<'source>,
    ) -> Result<ControlFlow<()>, Domain>,
    finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
    failure: fn(&mut State, ObjectModelError<Domain>),
    name_failure: fn(ProjectionError) -> Domain,
) -> Result<Projection, ObjectModelError<Domain>> {
    let producer = |source| ObjectModelError::Members(CollectionSourceError::Producer(source));
    if member_step_checkpoint(context)
        .map_err(producer)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let reuse_entry = context.can_retire_local_preparation();
    let resident = declared_members_resident::<State, Domain>().map_err(producer)?;
    let selecting = size_of::<Option<Selection<Domain>>>();
    let visiting =
        size_of::<SourceOccurrence<'source>>() + size_of::<Result<ControlFlow<()>, Domain>>();
    let completing = size_of::<Result<Projection, ObjectModelError<Domain>>>()
        + size_of::<Result<ControlFlow<(), Projection>, ProjectionError>>();
    // A detached position is delivered only after selection has returned.
    // The typed completion runs once the member loop has ended.
    let shared = selecting.max(visiting).max(completing);
    let bytes = crate::checked_workspace_size(resident, &[shared]).map_err(producer)?;
    let mut invoke = |mut selected: Option<Selected>, mut initial: Option<Selection<Domain>>| {
        let mut previous = None;
        let mut index = 0;
        let result = loop {
            let selection = initial.take().unwrap_or_else(|| {
                select_member(
                    context,
                    capture,
                    object,
                    names,
                    previous,
                    index,
                    name_failure,
                    &mut selected,
                )
            });
            match selection {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => break Ok(Projection::Stopped),
                Err(source) => break Err(ObjectModelError::Members(source)),
            }
            match member_step_checkpoint(context) {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => break Ok(Projection::Stopped),
                Err(source) => break Err(producer(source)),
            }
            let Some((member, position, resume)) = selected.take() else {
                break Ok(Projection::Completed);
            };
            let occurrence = SourceOccurrence::at(object, position);
            match with_occurrence(index, || visit(state, member, occurrence)) {
                Ok(ControlFlow::Continue(())) => {
                    previous = Some(resume);
                    index += 1;
                }
                Ok(ControlFlow::Break(())) => break Ok(Projection::Stopped),
                Err(source) => break Err(member_failure(index, source)),
            }
        };
        Ok(finish_invocation(capture, state, result, finish, failure))
    };
    let preparation = if reuse_entry {
        selection_workspace::<Domain>(false)
            .map_err(producer)?
            .saturating_sub(shared as u64)
    } else {
        0
    };
    let visited = match (reuse_entry, preparation) {
        (false, _) => {
            context.with_local_scratch(bytes, || invoke(None, None), std::convert::identity)
        }
        (true, 0) => context.with_local_scratch(
            bytes,
            || {
                let (selected, first) = select_first(context, capture, object, names, name_failure);
                invoke(selected, Some(first))
            },
            std::convert::identity,
        ),
        (true, preparation) => context.with_prepared_local_scratch(
            bytes,
            preparation,
            |preparation| {
                if !preparation.has_frame() {
                    return Err(record_fault(ProjectionError::MissingScratchContinuation));
                }
                let (selected, first) = select_first(context, capture, object, names, name_failure);
                // The declaration's retained frame already owns this position and its result.
                preparation.complete();
                invoke(selected, Some(first))
            },
            std::convert::identity,
        ),
    }
    .map_err(producer)?;
    Ok(visited.continue_value().unwrap_or(Projection::Stopped))
}

fn member_step_checkpoint(context: &SourceContext<'_>) -> Result<ControlFlow<()>, ProjectionError> {
    Ok(context
        .local_source_checkpoint()
        .map_err(record_fault)?
        .unwrap_or(ControlFlow::Continue(())))
}

#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
fn select_member<Domain: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    object: &SourceObject<'_>,
    names: &[&str],
    previous: Option<SourceMemberResume>,
    index: usize,
    name_failure: fn(ProjectionError) -> Domain,
    selected: &mut Option<Selected>,
) -> Result<ControlFlow<()>, CollectionSourceError<Domain>> {
    let bytes = selection_workspace::<Domain>(true).map_err(CollectionSourceError::Producer)?;
    let walked = context.with_local_scratch(
        bytes,
        || {
            select_admitted_member(
                context,
                capture,
                object,
                names,
                previous,
                index,
                name_failure,
                selected,
            )
        },
        CollectionSourceError::Producer,
    )?;
    Ok(walked.continue_value().unwrap_or(ControlFlow::Break(())))
}

fn selection_workspace<Domain: Error + 'static>(
    separate_frame: bool,
) -> Result<u64, ProjectionError> {
    let resident = crate::checked_workspace_size(
        0,
        &[
            size_of::<(
                &SourceContext<'_>,
                &TypedFailureCapture,
                &SourceObject<'_>,
                &[&str],
            )>(),
            size_of::<Option<SourceMemberResume>>(),
            size_of::<VisitationState<'_, ProjectionError>>(),
            3 * size_of::<bool>(),
            if separate_frame {
                size_of::<ScratchGrant<'_>>()
            } else {
                0
            },
        ],
    )?;
    let walking = crate::checked_workspace_size(
        0,
        &[
            size_of::<(
                &mut Option<Selected>,
                &mut bool,
                &mut bool,
                &mut bool,
                &VisitationState<'_, ProjectionError>,
                &SourceContext<'_>,
                &[&str],
                usize,
            )>(),
            size_of::<(WireText<'_>, SourcePosition, SourceMemberResume)>(),
            size_of::<Result<ControlFlow<(), bool>, ProjectionError>>(),
            size_of::<Result<ControlFlow<()>, ProjectionError>>(),
        ],
    )?;
    let finishing = crate::checked_workspace_size(
        0,
        &[
            size_of::<Result<Projection, ProjectionVisitError<ProjectionError>>>(),
            size_of::<Result<ControlFlow<()>, CollectionSourceError<Domain>>>(),
            if separate_frame {
                size_of::<Result<ControlFlow<(), ControlFlow<()>>, CollectionSourceError<Domain>>>()
            } else {
                0
            },
        ],
    )?;
    // Once the provider returns, the borrowed name and delivery frame are
    // gone. Completion reuses that workspace with the original typed state.
    resident
        .checked_add(walking.max(finishing))
        .ok_or(ProjectionError::WorkspaceSizeOverflow)
}

#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
fn select_admitted_member<Domain: Error + 'static>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    object: &SourceObject<'_>,
    names: &[&str],
    previous: Option<SourceMemberResume>,
    index: usize,
    name_failure: fn(ProjectionError) -> Domain,
    selected: &mut Option<Selected>,
) -> Result<ControlFlow<()>, CollectionSourceError<Domain>> {
    let producer = CollectionSourceError::Producer;
    if member_step_checkpoint(context)
        .map_err(producer)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let delivery = VisitationState::with_capture(capture);
    let mut called = false;
    let mut stopped = false;
    let mut failed_name = false;
    let walked =
        object
            .provider()
            .visit_next_member_position(previous, &mut |name, position, resume| {
                if called {
                    record_fault(if stopped {
                        ProjectionError::ContinueAfterStop
                    } else {
                        ProjectionError::RepeatedRoot
                    });
                    return ControlFlow::Break(());
                }
                called = true;
                let flow = delivery.deliver_retained(|| {
                    with_occurrence(index, || {
                        match context.local_source_checkpoint() {
                            Ok(Some(ControlFlow::Break(()))) => return Ok(ControlFlow::Break(())),
                            Ok(_) => {}
                            Err(source) => {
                                record_fault(source);
                                return Ok(ControlFlow::Break(()));
                            }
                        }
                        let mut member = None;
                        for (field, expected) in names.iter().enumerate() {
                            match name.try_equals_in(expected, context) {
                                Ok(ControlFlow::Continue(true)) => {
                                    member = Some(DeclaredSourceMember::Known(field));
                                    break;
                                }
                                Ok(ControlFlow::Continue(false)) => {}
                                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                                Err(source) => {
                                    failed_name = true;
                                    return Err(source);
                                }
                            }
                        }
                        let member = member
                            .unwrap_or_else(|| DeclaredSourceMember::Unknown(name.utf8_len()));
                        *selected = Some((member, position, resume));
                        Ok(ControlFlow::Continue(()))
                    })
                });
                stopped = flow.is_break();
                flow
            });
    match delivery.finish(walked) {
        Ok(Projection::Completed) => Ok(ControlFlow::Continue(())),
        Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
        Err(ProjectionVisitError::Visitor { source }) => Err(CollectionSourceError::Element {
            index,
            source: name_failure(source),
        }),
        Err(ProjectionVisitError::Projection { source }) if failed_name => {
            Err(CollectionSourceError::Projection { index, source })
        }
        Err(ProjectionVisitError::Projection { source }) => Err(producer(source)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{SourceNode, SourceObjectProvider, SourceProvider, SourceVisitor};

    #[derive(Debug)]
    struct BadStep(ProjectionError);

    impl SourceProvider for BadStep {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("invalid member step must not open its value")
        }
    }

    impl SourceObjectProvider for BadStep {
        fn visit_member_positions(
            &self,
            _: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            panic!("expected the member step")
        }

        fn can_step_members(&self) -> bool {
            true
        }

        fn visit_next_member_position(
            &self,
            _: Option<SourceMemberResume>,
            visit: &mut dyn FnMut(
                WireText<'_>,
                SourcePosition,
                SourceMemberResume,
            ) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            if self.0 == ProjectionError::ProducerStopped {
                return ControlFlow::Break(());
            }
            let resume = SourceMemberResume {
                start: 0,
                end: 1,
                container: None,
            };
            visit(WireText::Utf8("value"), SourcePosition::new(0), resume)?;
            visit(WireText::Utf8("value"), SourcePosition::new(0), resume)
        }
    }

    #[test]
    fn member_steps_reject_spurious_stops_and_repeated_deliveries() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        for expected in [
            ProjectionError::ProducerStopped,
            ProjectionError::RepeatedRoot,
        ] {
            let root = crate::source_object_root(&BadStep(expected), &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("expected an object");
                };
                let selected = crate::with_typed_failure_scope(|capture| {
                    let mut selected = None;
                    select_member(
                        &context,
                        capture,
                        object,
                        &["value"],
                        None,
                        0,
                        std::convert::identity,
                        &mut selected,
                    )
                });
                assert!(matches!(selected,
                    Err(crate::TypedFailureBoundaryError::Operation(CollectionSourceError::Producer(source)))
                        if source == expected
                ));
                assert_eq!(account.retained(), 32);
                ControlFlow::Continue(())
            });
            assert!(root.is_continue());
        }
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    use crate::{
        LocalScratchFrame, ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt,
    };
    use std::cell::Cell;

    #[derive(Debug)]
    struct Account {
        retired_bytes: Cell<u64>,
        stop_on_retirement: bool,
    }

    impl LocalScratchFrame for &Account {
        fn retire_preparation(&mut self, bytes: u64) {
            self.retired_bytes.set(bytes);
        }
    }
    impl ScratchAccount for Account {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(if self.stop_on_retirement && self.retired_bytes.get() > 0 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            })
        }

        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            panic!("the first step uses its prepared frame")
        }
        fn with_local_scratch(
            &self,
            bytes: u64,
            resume: &mut dyn FnMut(),
        ) -> Result<(), ScratchRefusal> {
            assert!(bytes > 0);
            assert_eq!(
                self.retired_bytes.get(),
                0,
                "selection continued after retirement"
            );
            resume();
            Ok(())
        }
        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            panic!()
        }
        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
        fn can_retire_local_preparation(&self) -> bool {
            true
        }
        fn with_prepared_local_scratch(
            &self,
            _: u64,
            resume: &mut dyn FnMut(Option<&mut dyn LocalScratchFrame>),
        ) -> Result<(), ScratchRefusal> {
            let mut frame = self;
            resume(Some(&mut frame));
            Ok(())
        }
    }

    #[derive(Debug)]
    struct SingleMember;
    impl SourceProvider for SingleMember {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("this witness stops before opening the selected value")
        }
    }
    impl SourceObjectProvider for SingleMember {
        fn visit_member_positions(
            &self,
            _: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            panic!("expected a single member step")
        }
        fn can_step_members(&self) -> bool {
            true
        }
        fn visit_next_member_position(
            &self,
            previous: Option<SourceMemberResume>,
            visit: &mut dyn FnMut(
                WireText<'_>,
                SourcePosition,
                SourceMemberResume,
            ) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            assert!(previous.is_none());
            visit(
                WireText::Utf8("unlisted"),
                SourcePosition::new(0),
                SourceMemberResume {
                    start: 0,
                    end: 1,
                    container: None,
                },
            )
        }
    }

    #[test]
    fn the_first_selection_retires_its_preparation_before_visiting_the_value() {
        for stop_on_retirement in [false, true] {
            let account = Account {
                retired_bytes: Cell::new(0),
                stop_on_retirement,
            };
            let context = SourceContext::charged(&account);
            let mut state = (&account, false);
            let names = if stop_on_retirement {
                &["unlisted"]
            } else {
                &["value"]
            };
            let root = crate::source_object_root(&SingleMember, &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("expected an object");
                };
                let projected = crate::with_typed_failure_scope(|capture| {
                    visit_declared_members(
                        &context,
                        capture,
                        object,
                        &mut state,
                        names,
                        |(account, visited), member, _| {
                            assert!(matches!(member, DeclaredSourceMember::Unknown(8)));
                            assert!(
                                account.retired_bytes.get() > 0,
                                "the completed selection still occupied its frame"
                            );
                            *visited = true;
                            Ok(ControlFlow::Break(()))
                        },
                        |_| panic!("stopped value completed"),
                        |_, _| panic!("stop became a model error"),
                        std::convert::identity::<ProjectionError>,
                    )
                });
                assert!(matches!(projected, Ok(Projection::Stopped)));
                ControlFlow::Continue(())
            });
            assert!(root.is_continue());
            assert!(account.retired_bytes.get() > 0);
            assert_eq!(state.1, !stop_on_retirement);
        }
    }

    #[test]
    fn an_existing_local_stop_precedes_a_new_object_step() {
        #[derive(Debug)]
        struct Stopped;
        impl crate::ScratchAccount for Stopped {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                panic!("a stopped object must not reserve a member frame")
            }
            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
                panic!("a stopped object acquired no scratch")
            }
            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                panic!("a stopped object admitted no entries")
            }
            fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
                Some(ControlFlow::Break(()))
            }
        }
        let context = SourceContext::charged(&Stopped);
        let root =
            crate::source_object_root(&BadStep(ProjectionError::RepeatedRoot), &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("expected an object")
                };
                let visited = crate::with_typed_failure_scope(|capture| {
                    visit_declared_members(
                        &context,
                        capture,
                        object,
                        &mut (),
                        &["value"],
                        |(), _, _| panic!("stopped member callback ran"),
                        |()| panic!("stopped declaration completed"),
                        |(), _| panic!("stop was converted to failure"),
                        std::convert::identity::<ProjectionError>,
                    )
                });
                assert!(matches!(visited, Ok(Projection::Stopped)));
                ControlFlow::Continue(())
            });
        assert!(root.is_continue());
    }
}
