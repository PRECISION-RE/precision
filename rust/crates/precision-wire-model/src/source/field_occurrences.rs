use std::{error::Error, ops::ControlFlow};

use super::{
    SourceFieldVisitError, SourceNode, SourceOccurrence, SourceShape, SourceShapeError,
    collection_state::admit_consumer, element_occurrences, member_occurrences,
    visit_source_element_occurrences, visit_source_member_occurrences,
};
use crate::{
    CollectionSourceError, Projection, ProjectionError, ScratchGrant, ScratchRefusal,
    SourceContext, TypedFailureCapture, checked_workspace_size, projection_checkpoint,
    traversal::root_scope::{RootScope, record_fault},
};

mod matcher;

/// Visits every matching object occurrence or the declared positional field.
///
/// Declaration validation remains with the model; an absent field produces no callback.
/// Object names compare their decoded characters.
/// `position` and the callback's collection ordinal are zero-based.
/// Child nodes and occurrence authority remain inside their callback.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{SourceNode, visit_source_field_occurrences};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(source: SourceNode<'_>) {
///     let mut escaped = None;
///     let _ = visit_source_field_occurrences::<Infallible>(source, "field", 0, &mut |_, _, node| {
///         escaped = Some(node);
///         Ok(ControlFlow::Continue(()))
///     });
///     drop(escaped);
/// }
/// ```
///
/// ```compile_fail,E0521
/// use precision_wire_model::{SourceNode, visit_source_field_occurrences};
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(source: SourceNode<'_>) {
///     let mut escaped = None;
///     let _ = visit_source_field_occurrences::<Infallible>(source, "field", 0, &mut |_, occurrence, _| {
///         escaped = Some(occurrence);
///         Ok(ControlFlow::Continue(()))
///     });
///     drop(escaped);
/// }
/// ```
///
/// # Errors
/// Original indexed consumer/protocol failure or a non-struct root shape.
pub fn visit_source_field_occurrences<E: Error + 'static>(
    source: SourceNode<'_>,
    name: &str,
    position: usize,
    visitor: &mut (
             impl FnMut(usize, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E>
             + ?Sized
         ),
) -> Result<Projection, SourceFieldVisitError<E>> {
    field_occurrences_operation(None, source, name, position, visitor, None)
}

/// Replays a declared field with traversal and child state charged to the original account.
///
/// Child nodes and occurrence authority remain inside their callback.
///
/// # Errors
/// Original workspace, indexed consumer, producer protocol or root-shape refusal.
pub fn visit_source_field_occurrences_in<E: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    name: &str,
    position: usize,
    visitor: &mut (
             impl FnMut(usize, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E>
             + ?Sized
         ),
) -> Result<Projection, SourceFieldVisitError<E>> {
    field_occurrences_in(context, source, name, position, visitor, None)
}

/// Replays a field within the caller's original typed-failure owner.
///
/// The caller retains the capture and the returned error through its transfer.
///
/// # Errors
/// Original workspace, indexed consumer, producer protocol or root-shape refusal.
pub fn visit_source_field_occurrences_in_with_capture<E: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    name: &str,
    position: usize,
    visitor: &mut (
             impl FnMut(usize, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E>
             + ?Sized
         ),
    capture: &crate::TypedFailureCapture,
) -> Result<Projection, SourceFieldVisitError<E>> {
    field_occurrences_in(context, source, name, position, visitor, Some(capture))
}

#[expect(
    clippy::expect_used,
    reason = "the local capture exists exactly when none was supplied"
)]
fn field_occurrences_in<E: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    name: &str,
    position: usize,
    visitor: &mut (
             impl FnMut(usize, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E>
             + ?Sized
         ),
    capture: Option<&crate::TypedFailureCapture>,
) -> Result<Projection, SourceFieldVisitError<E>> {
    let _scope = RootScope::enter();
    if projection_checkpoint().map_err(producer_error)?.is_break() {
        return Ok(Projection::Stopped);
    }
    match context.local_source_checkpoint().map_err(producer_error)? {
        Some(ControlFlow::Continue(())) => {
            return field_occurrences_locally(context, source, name, position, visitor, capture);
        }
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    let local_capture;
    let ControlFlow::Continue(visitor_grant) =
        admit_consumer::<E, _>(context, visitor).map_err(SourceFieldVisitError::Occurrences)?
    else {
        return Ok(Projection::Stopped);
    };
    let bytes = checked_workspace_size(
        0,
        &[
            size_of::<SourceNode<'_>>(),
            size_of::<&str>(),
            size_of::<usize>(),
            size_of::<Option<&TypedFailureCapture>>(),
            size_of::<Option<TypedFailureCapture>>(),
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<Result<ScratchGrant<'_>, ProjectionError>>(),
            size_of::<ScratchGrant<'_>>(),
            size_of::<Result<ControlFlow<(), ScratchGrant<'_>>, SourceFieldVisitError<E>>>(),
            size_of::<Result<Projection, SourceFieldVisitError<E>>>(),
        ],
    )
    .map_err(record_fault)
    .map_err(producer_error)?;
    let frame = context
        .reserve(1, bytes)
        .map_err(|source| record_fault(source.into()));
    if projection_checkpoint().map_err(producer_error)?.is_break() {
        return Ok(Projection::Stopped);
    }
    let frame = frame.map_err(producer_error)?;
    local_capture = capture.is_none().then(TypedFailureCapture::new);
    let capture = capture
        .or(local_capture.as_ref())
        .expect("field failure capture");
    let outcome = field_occurrences_operation(
        Some(context),
        source,
        name,
        position,
        visitor,
        Some(capture),
    );
    drop(frame);
    drop(visitor_grant);
    finish_cleanup(outcome)
}

fn field_occurrences_locally<E: Error + 'static, Visitor>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    name: &str,
    position: usize,
    visitor: &mut Visitor,
    capture: Option<&TypedFailureCapture>,
) -> Result<Projection, SourceFieldVisitError<E>>
where
    Visitor:
        FnMut(usize, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E> + ?Sized,
{
    let visitor_bytes = size_of_val(visitor);
    let routed = match source {
        SourceNode::Object(object) => {
            let bytes = matcher::local_workspace(
                matcher::named::<E, Visitor>,
                size_of::<(
                    &SourceContext<'_>,
                    &super::SourceObject<'_>,
                    Option<&TypedFailureCapture>,
                )>(),
                visitor_bytes,
            )?;
            context.with_local_scratch(
                bytes,
                || {
                    let mut matcher = matcher::named((Some(context), name, visitor));
                    member_occurrences::visit_locally(context, object, &mut matcher, capture, 0)
                        .map_err(SourceFieldVisitError::Occurrences)
                },
                producer_error,
            )
        }
        SourceNode::Sequence(sequence) => {
            let bytes = matcher::local_workspace(
                matcher::positional::<E, Visitor>,
                size_of::<(
                    &SourceContext<'_>,
                    &super::SourceSequence<'_>,
                    Option<&TypedFailureCapture>,
                )>(),
                visitor_bytes,
            )?;
            context.with_local_scratch(
                bytes,
                || {
                    let mut matcher = matcher::positional((position, visitor));
                    element_occurrences::local::visit_elements(
                        context,
                        sequence,
                        &mut matcher,
                        capture,
                        0,
                    )
                    .map_err(SourceFieldVisitError::Occurrences)
                },
                producer_error,
            )
        }
        other => return refuse_field_shape(other, capture),
    };
    finish_cleanup(routed.map(|outcome| outcome.continue_value().unwrap_or(Projection::Stopped)))
}

fn field_occurrences_operation<E: Error + 'static, Visitor>(
    context: Option<&SourceContext<'_>>,
    source: SourceNode<'_>,
    name: &str,
    position: usize,
    visitor: &mut Visitor,
    capture: Option<&TypedFailureCapture>,
) -> Result<Projection, SourceFieldVisitError<E>>
where
    Visitor:
        FnMut(usize, SourceOccurrence<'_>, SourceNode<'_>) -> Result<ControlFlow<()>, E> + ?Sized,
{
    match source {
        SourceNode::Object(object) => match context {
            Some(context) => {
                let ControlFlow::Continue(setup) = matcher::admit_setup::<E, _, _, _>(
                    context,
                    matcher::named::<E, Visitor>,
                    size_of::<(
                        &SourceContext<'_>,
                        &super::SourceObject<'_>,
                        Option<&TypedFailureCapture>,
                    )>(),
                )?
                else {
                    return Ok(Projection::Stopped);
                };
                matcher::visit_charged(
                    context,
                    setup,
                    (Some(context), name, visitor),
                    matcher::named::<E, Visitor>,
                    move |matcher, consumer| {
                        member_occurrences::visit_prepared(
                            context,
                            object,
                            &mut *matcher,
                            capture,
                            consumer,
                        )
                    },
                )
            }
            None => {
                visit_source_member_occurrences(object, &mut matcher::named((None, name, visitor)))
                    .map_err(SourceFieldVisitError::Occurrences)
            }
        },
        SourceNode::Sequence(sequence) => match context {
            Some(context) => {
                let ControlFlow::Continue(setup) = matcher::admit_setup::<E, _, _, _>(
                    context,
                    matcher::positional::<E, Visitor>,
                    size_of::<(
                        &SourceContext<'_>,
                        &super::SourceSequence<'_>,
                        Option<&TypedFailureCapture>,
                    )>(),
                )?
                else {
                    return Ok(Projection::Stopped);
                };
                matcher::visit_charged(
                    context,
                    setup,
                    (position, visitor),
                    matcher::positional::<E, Visitor>,
                    move |matcher, consumer| {
                        element_occurrences::visit_prepared(
                            context,
                            sequence,
                            &mut *matcher,
                            capture,
                            consumer,
                        )
                    },
                )
            }
            None => visit_source_element_occurrences(
                sequence,
                &mut matcher::positional((position, visitor)),
            )
            .map_err(SourceFieldVisitError::Occurrences),
        },
        other => refuse_field_shape(other, capture),
    }
}

fn refuse_field_shape<E: Error + 'static>(
    source: SourceNode<'_>,
    capture: Option<&TypedFailureCapture>,
) -> Result<Projection, SourceFieldVisitError<E>> {
    let error = SourceFieldVisitError::Shape(SourceShapeError::MismatchChoices {
        expected: &[SourceShape::Object, SourceShape::Sequence],
        found: source.shape(),
    });
    match capture {
        None => Err(error),
        Some(capture) => match capture.capture() {
            Ok(true) => Err(error),
            Ok(false) => Ok(Projection::Stopped),
            Err(source) => Err(producer_error(source)),
        },
    }
}

fn producer_error<E: Error + 'static>(source: ProjectionError) -> SourceFieldVisitError<E> {
    SourceFieldVisitError::Occurrences(CollectionSourceError::Producer(source))
}

fn finish_cleanup<E: Error + 'static>(
    outcome: Result<Projection, SourceFieldVisitError<E>>,
) -> Result<Projection, SourceFieldVisitError<E>> {
    let projection = outcome?;
    match projection_checkpoint().map_err(producer_error)? {
        ControlFlow::Break(()) => Ok(Projection::Stopped),
        ControlFlow::Continue(()) => Ok(projection),
    }
}

#[cfg(test)]
mod tests {
    use std::{convert::Infallible, ops::ControlFlow};

    use super::*;
    use crate::{
        SourceObjectProvider, SourcePosition, SourceProvider, SourceSequenceProvider,
        SourceVisitor, WireText, source::test_support::LimitedScratchAccount, source_object_root,
        source_sequence_root,
    };

    #[derive(Debug)]
    struct Fields;

    impl SourceProvider for Fields {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            visitor(SourceNode::Null)
        }
    }

    impl SourceObjectProvider for Fields {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("pieces"), SourcePosition::new(41))?;
            visitor(WireText::Utf8("size"), SourcePosition::new(73))
        }
    }

    impl SourceSequenceProvider for Fields {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(41))?;
            visitor(SourcePosition::new(73))
        }
    }

    #[derive(Debug)]
    struct LocalFieldAccount<'account>(&'account LimitedScratchAccount);

    impl crate::ScratchAccount for LocalFieldAccount<'_> {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(ControlFlow::Continue(()))
        }

        fn reserve(
            &self,
            count: u64,
            bytes: u64,
        ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
            self.0.reserve(count, bytes)
        }

        fn release(&self, token: crate::ReleaseToken, count: u64, bytes: u64) {
            self.0.release(token, count, bytes);
        }

        fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
            self.0.admit_entries(count)
        }
    }

    #[test]
    fn field_occurrence_visitation_uses_the_collection_ordinal_instead_of_the_provider_position() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let local_account = LocalFieldAccount(&account);
        let local = SourceContext::charged(&local_account);
        let sibling = context.reserve(1, 32).unwrap();
        for (name, ordinal, expected) in [
            ("pieces", 0, Some((0, 41))),
            ("size", 1, Some((1, 73))),
            ("unknown", 2, None),
        ] {
            for context in [None, Some(&context), Some(&local)] {
                let mut inspect = |node: SourceNode<'_>| {
                    let mut observed = None;
                    let mut visitor =
                        |index, occurrence: SourceOccurrence<'_>, _: SourceNode<'_>| {
                            assert!(
                                observed
                                    .replace((index, occurrence.position().value()))
                                    .is_none()
                            );
                            Ok(ControlFlow::Continue(()))
                        };
                    let result = if let Some(context) = context {
                        visit_source_field_occurrences_in::<Infallible>(
                            context,
                            node,
                            name,
                            ordinal,
                            &mut visitor,
                        )
                    } else {
                        visit_source_field_occurrences::<Infallible>(
                            node,
                            name,
                            ordinal,
                            &mut visitor,
                        )
                    };
                    assert!(matches!(result, Ok(Projection::Completed)), "{result:?}");
                    assert_eq!(observed, expected);
                    ControlFlow::Continue(())
                };
                assert!(source_object_root(&Fields, &mut inspect).is_continue());
                assert!(source_sequence_root(&Fields, &mut inspect).is_continue());
                assert_eq!(account.retained(), 32);
            }
        }
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
