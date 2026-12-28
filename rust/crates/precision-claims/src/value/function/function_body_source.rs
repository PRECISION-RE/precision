//! Streaming function-body source: the ranges are nonempty, of one image stage, nonempty each, and strictly
//! increasing with no overlap or adjacency; the validated body is projected member by member, unmaterialized.

use std::cell::RefCell;
use std::fmt;
use std::ops::ControlFlow;

use precision_binary_model::{ImageStage, StageRange};
use precision_wire_model::{
    CanonicalSequence, CanonicalSequenceError, CollectionSourceError, MemberVisitor, ModelVisitor,
    NodeVisitor, Projection, SourceConstruction, SourceModel, SourceNode, SourceObject,
    SourceSequence, SourceShape, SourceShapeError, WireNode, WireObject, WireSequence, WireText,
    WireValue, visit_child_in, visit_source_member_occurrences_in, visit_source_sequence_in,
};
use thiserror::Error;

use super::FunctionBodyError;
use super::validate_body_range::validate_body_range;
use crate::FunctionBody;

const RANGES: &str = "ranges";

/// One range of a function body refused by its own model, or by the body rules.
#[derive(Debug, Error)]
pub enum FunctionBodyElementError {
    /// The range is not a valid stage range.
    #[error("function body range is invalid")]
    Range(#[source] <StageRange as SourceModel>::Error),
    /// The range violates the body rules (empty range or mixed stages).
    #[error("function body range violates the body rules")]
    Body(#[source] FunctionBodyError),
}

/// One member of a function body refused by its name, its repetition or its ranges.
#[derive(Debug, Error)]
pub enum FunctionBodyMemberError {
    /// Original member-name projection protocol failure.
    #[error("function body member name projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
    /// A member outside the declaration.
    #[error("unknown function body member of {decoded_bytes} bytes")]
    Unknown {
        /// Decoded byte length of the refused name.
        decoded_bytes: usize,
    },
    /// The ranges member repeats.
    #[error("function body member ranges repeats")]
    Duplicate,
    /// The ranges are not a sequence.
    #[error("function body ranges are not a sequence")]
    RangesShape(#[source] SourceShapeError),
    /// A range is invalid, or the sequence protocol failed.
    #[error("function body ranges are invalid")]
    Ranges(#[source] CollectionSourceError<FunctionBodyElementError>),
}

/// Source failure of a function body.
#[derive(Debug, Error)]
pub enum FunctionBodySourceError {
    /// The source is not an object.
    #[error("invalid function body source representation")]
    Shape(#[from] SourceShapeError),
    /// The members are not the declared member.
    #[error("invalid function body members")]
    Members(#[from] CollectionSourceError<FunctionBodyMemberError>),
    /// The ranges member is absent.
    #[error("function body ranges are absent")]
    Missing,
    /// The body has no ranges.
    #[error("function body violates its owner rules")]
    Body(#[from] FunctionBodyError),
    /// The ranges are not in strictly increasing order without overlap or adjacency.
    #[error("function body ranges are out of canonical order")]
    NotCanonical(#[from] CanonicalSequenceError),
    /// A validated range failed while it was projected; validation admitted it, so this is a protocol fault.
    #[error("function body range failed while projected")]
    Projected(#[source] CollectionSourceError<FunctionBodyElementError>),
    /// The allocator refused the admitted source backing.
    #[error("the function range allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The construction destination could not receive the original backing.
    #[error("the function range capacity transfer failed")]
    ConstructionCapacity(#[from] precision_wire_model::ConstructionCapacityError),
    /// The original checkpoint refused allocation of the next range.
    #[error("function range construction was interrupted")]
    ConstructionProjection(#[from] precision_wire_model::ProjectionError),
    /// The pass refused the scratch that retaining the ranges needs.
    #[error("function body source scratch refused")]
    Scratch(#[from] ::precision_wire_model::ScratchRefusal),
    /// A claimed typed stop did not return its original cause.
    #[error("function body typed stop has no returned cause")]
    UnreportedTypedFailure,
}

fn visit_element_diagnostics(
    source: &mut FunctionBodyElementError,
    visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
    match source {
        FunctionBodyElementError::Range(source) => {
            StageRange::visit_source_failure_diagnostics(source, visitor)
        }
        FunctionBodyElementError::Body(_) => Ok(ControlFlow::Continue(())),
    }
}

fn projection_stopped() -> Result<bool, FunctionBodySourceError> {
    precision_wire_model::projection_checkpoint()
        .map(|outcome| outcome.is_break())
        .map_err(|source| FunctionBodySourceError::Members(CollectionSourceError::Producer(source)))
}

fn record_replay_failure(
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &RefCell<Option<FunctionBodySourceError>>,
    error: FunctionBodySourceError,
) {
    capture.retain_failure(
        failure,
        || error,
        |source| FunctionBodySourceError::Members(CollectionSourceError::Producer(source)),
    );
}

/// Validates the ranges with bounded state: the first failure of each rule, then the canonical order last.
fn validate(
    context: &::precision_wire_model::SourceContext<'_>,
    object: &SourceObject<'_>,
    mut retain: impl FnMut(StageRange) -> Result<ControlFlow<()>, FunctionBodySourceError>,
) -> Result<ControlFlow<()>, FunctionBodySourceError> {
    if projection_stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    let mut seen = false;
    let mut count = 0_usize;
    let mut stage: Option<ImageStage> = None;
    let mut order = CanonicalSequence::new();
    let mut refused = None;
    let members =
        visit_source_member_occurrences_in(context, object, &mut |name, _occurrence, node| {
            let ControlFlow::Continue(matches) = name
                .try_equals_in(RANGES, context)
                .map_err(FunctionBodyMemberError::Projection)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if !matches {
                return Err(FunctionBodyMemberError::Unknown {
                    decoded_bytes: name.utf8_len(),
                });
            }
            if seen {
                return Err(FunctionBodyMemberError::Duplicate);
            }
            seen = true;
            let SourceNode::Sequence(sequence) = node else {
                return Err(FunctionBodyMemberError::RangesShape(
                    SourceShapeError::Mismatch {
                        expected: SourceShape::Sequence,
                        found: node.shape(),
                    },
                ));
            };
            let ranges = visit_source_sequence_in(context, sequence, &mut |element| {
                let ControlFlow::Continue(range) =
                    <StageRange as SourceConstruction>::construct_direct(
                        &precision_wire_model::ModelOperation::raw(context),
                        element,
                    )
                    .map_err(FunctionBodyElementError::Range)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let expected = stage.unwrap_or(range.stage());
                validate_body_range(range, expected).map_err(FunctionBodyElementError::Body)?;
                stage = Some(expected);
                order.admit_related(range, |previous, next| {
                    previous.end_exclusive() < next.start().get()
                });
                count += 1;
                match retain(range) {
                    Ok(flow) => Ok::<_, FunctionBodyElementError>(flow),
                    Err(refusal) => {
                        refused = Some(refusal);
                        Ok(ControlFlow::Break(()))
                    }
                }
            })
            .map_err(FunctionBodyMemberError::Ranges)?;
            Ok(ranges.into())
        });
    if let Some(refusal) = refused {
        return Err(refusal);
    }
    if members? == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    if !seen {
        return Err(FunctionBodySourceError::Missing);
    }
    if count == 0 {
        return Err(FunctionBodyError::Empty.into());
    }
    order.finish()?;
    Ok(ControlFlow::Continue(()))
}

/// Borrowed sequence of the validated ranges, projected element by element.
struct RangesSource<'source, 'scope> {
    context: ::precision_wire_model::SourceContext<'source>,
    sequence: &'source SourceSequence<'source>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: &'scope RefCell<Option<FunctionBodySourceError>>,
}

impl fmt::Debug for RangesSource<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RangesSource")
            .finish_non_exhaustive()
    }
}

impl WireValue for RangesSource<'_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for RangesSource<'_, '_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let projected = visit_source_sequence_in(&self.context, self.sequence, &mut |element| {
            let mut flow = ControlFlow::Continue(());
            let outcome = <StageRange as SourceModel>::with_source(
                &precision_wire_model::ModelOperation::raw(&self.context),
                element,
                &mut |view: &dyn WireValue| {
                    flow = visit_child_in(&self.context, view, visitor);
                    flow
                },
            );
            match outcome {
                Ok(Projection::Completed) => Ok(flow),
                Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
                Err(source) => Err(FunctionBodyElementError::Range(source)),
            }
        });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                record_replay_failure(
                    self.capture,
                    self.failure,
                    FunctionBodySourceError::Projected(error),
                );
                ControlFlow::Break(())
            }
        }
    }
}

/// Borrowed view of the validated body: its one ranges member, streamed from the source.
struct FunctionBodySource<'source, 'scope> {
    context: ::precision_wire_model::SourceContext<'source>,
    object: &'source SourceObject<'source>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: RefCell<Option<FunctionBodySourceError>>,
}

impl fmt::Debug for FunctionBodySource<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FunctionBodySource")
            .finish_non_exhaustive()
    }
}

impl WireValue for FunctionBodySource<'_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl WireObject for FunctionBodySource<'_, '_> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let projected =
            visit_source_member_occurrences_in(&self.context, self.object, &mut |name,
                                                                                 _occurrence,
                                                                                 node|
             -> Result<
                ControlFlow<()>,
                FunctionBodyMemberError,
            > {
                let matches = match name
                    .try_equals_in(RANGES, &self.context)
                    .map_err(FunctionBodyMemberError::Projection)?
                {
                    ControlFlow::Continue(matches) => matches,
                    ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                };
                if !matches {
                    return Ok(ControlFlow::Continue(()));
                }
                let SourceNode::Sequence(sequence) = node else {
                    return Ok(ControlFlow::Break(()));
                };
                if precision_wire_model::projection_checkpoint()
                    .map_err(FunctionBodyMemberError::Projection)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                let _ranges = match self.context.reserve(
                    1,
                    (size_of::<RangesSource<'_, '_>>()
                        + size_of::<precision_wire_model::ScratchGrant<'_>>())
                        as u64,
                ) {
                    Ok(grant) => grant,
                    Err(source) => {
                        record_replay_failure(
                            self.capture,
                            &self.failure,
                            FunctionBodySourceError::Scratch(source),
                        );
                        return Ok(ControlFlow::Break(()));
                    }
                };
                let ranges = RangesSource {
                    context: self.context,
                    sequence,
                    capture: self.capture,
                    failure: &self.failure,
                };
                let flow = visitor(WireText::Utf8(RANGES), WireNode::Sequence(&ranges));
                if self.failure.borrow().is_some() {
                    return Ok(ControlFlow::Break(()));
                }
                Ok(flow)
            });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                record_replay_failure(
                    self.capture,
                    &self.failure,
                    FunctionBodySourceError::Members(error),
                );
                ControlFlow::Break(())
            }
        }
    }

    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let projected =
            visit_source_member_occurrences_in(&self.context, self.object, &mut |name, _, node| {
                let ControlFlow::Continue(matches) = name
                    .try_equals_in(RANGES, &self.context)
                    .map_err(FunctionBodyMemberError::Projection)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if !matches {
                    return Ok(ControlFlow::Continue(()));
                }
                let SourceNode::Sequence(sequence) = node else {
                    return Ok(ControlFlow::Break(()));
                };
                let project = |root: &mut NodeVisitor<'_>| {
                    precision_wire_model::project_represented_sequence(
                        &self.context,
                        self.capture,
                        &self.failure,
                        |source| {
                            FunctionBodySourceError::Members(CollectionSourceError::Producer(
                                source,
                            ))
                        },
                        FunctionBodySourceError::Scratch,
                        || RangesSource {
                            context: self.context,
                            sequence,
                            capture: self.capture,
                            failure: &self.failure,
                        },
                        root,
                    )
                };
                Ok::<_, FunctionBodyMemberError>(precision_wire_model::visit_represented_value(
                    &self.context,
                    WireText::Utf8(RANGES),
                    self.capture,
                    &self.failure,
                    |source| {
                        FunctionBodySourceError::Members(CollectionSourceError::Producer(source))
                    },
                    FunctionBodySourceError::Scratch,
                    project,
                    visitor,
                ))
            });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                record_replay_failure(
                    self.capture,
                    &self.failure,
                    FunctionBodySourceError::Members(error),
                );
                ControlFlow::Break(())
            }
        }
    }
}

impl SourceModel for FunctionBody {
    type Error = FunctionBodySourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            FunctionBodySourceError::Shape(_)
            | FunctionBodySourceError::Missing
            | FunctionBodySourceError::Body(_)
            | FunctionBodySourceError::NotCanonical(_) => SourceFailureClass::SemanticRejection,
            FunctionBodySourceError::Members(source) => source.classify(|member| match member {
                FunctionBodyMemberError::Projection(_) => SourceFailureClass::Operational,
                FunctionBodyMemberError::Unknown { .. }
                | FunctionBodyMemberError::Duplicate
                | FunctionBodyMemberError::RangesShape(_) => SourceFailureClass::SemanticRejection,
                FunctionBodyMemberError::Ranges(source) => {
                    source.classify(|element| match element {
                        FunctionBodyElementError::Range(source) => {
                            StageRange::classify_source_failure(source)
                        }
                        FunctionBodyElementError::Body(_) => SourceFailureClass::SemanticRejection,
                    })
                }
            }),
            FunctionBodySourceError::Projected(_) => SourceFailureClass::Unknown,
            FunctionBodySourceError::Allocation(_)
            | FunctionBodySourceError::ConstructionCapacity(_)
            | FunctionBodySourceError::ConstructionProjection(_)
            | FunctionBodySourceError::Scratch(_)
            | FunctionBodySourceError::UnreportedTypedFailure => SourceFailureClass::Operational,
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            FunctionBodySourceError::Members(source) => source.visit_diagnostics(
                |member, visitor| match member {
                    FunctionBodyMemberError::Ranges(source) => {
                        source.visit_diagnostics(visit_element_diagnostics, visitor)
                    }
                    FunctionBodyMemberError::Projection(_)
                    | FunctionBodyMemberError::Unknown { .. }
                    | FunctionBodyMemberError::Duplicate
                    | FunctionBodyMemberError::RangesShape(_) => Ok(ControlFlow::Continue(())),
                },
                visitor,
            ),
            FunctionBodySourceError::Projected(source) => {
                source.visit_diagnostics(visit_element_diagnostics, visitor)
            }
            FunctionBodySourceError::Shape(_)
            | FunctionBodySourceError::Missing
            | FunctionBodySourceError::Body(_)
            | FunctionBodySourceError::NotCanonical(_)
            | FunctionBodySourceError::Allocation(_)
            | FunctionBodySourceError::ConstructionCapacity(_)
            | FunctionBodySourceError::ConstructionProjection(_)
            | FunctionBodySourceError::Scratch(_)
            | FunctionBodySourceError::UnreportedTypedFailure => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = model_operation.context();
        if projection_stopped()? {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Object(object) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: source.shape(),
            }
            .into());
        };
        if validate(context, object, |_| Ok(ControlFlow::Continue(())))?.is_break() {
            return Ok(Projection::Stopped);
        }
        if projection_stopped()? {
            return Ok(Projection::Stopped);
        }
        let operation = |capture: &precision_wire_model::TypedFailureCapture| {
            let view = FunctionBodySource {
                context: *context,
                object,
                capture,
                failure: RefCell::new(None),
            };
            let outcome = visitor(&view);
            if let Some(error) = view.failure.into_inner() {
                return Err(error);
            }
            if projection_stopped()? {
                return Ok(ControlFlow::Break(()));
            }
            Ok(ControlFlow::Continue(outcome.into()))
        };
        let projection_error = |source| match source {
            precision_wire_model::ProjectionError::Scratch(source) => source.into(),
            source => FunctionBodySourceError::Members(CollectionSourceError::Producer(source)),
        };
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<FunctionBodySource<'_, '_>>(),
                size_of::<Option<precision_wire_model::TypedFailureCapture>>(),
                size_of::<Result<ControlFlow<(), Projection>, Self::Error>>(),
                size_of::<Result<ControlFlow<(), ControlFlow<(), Projection>>, Self::Error>>(),
                size_of_val(&operation),
            ],
        )
        .map_err(projection_error)?;
        let projected =
            model_operation.with_local_construction(bytes, operation, projection_error, || {
                FunctionBodySourceError::UnreportedTypedFailure
            })?;
        Ok(projected.continue_value().unwrap_or(Projection::Stopped))
    }
}

/// Streamed construction: the validated ranges are the owned body, which its owner admits in canonical order.
impl precision_wire_model::SourceConstruction for FunctionBody {
    type Value = Self;

    fn construct_direct(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, FunctionBodySourceError> {
        let context = model_operation.context();
        if projection_stopped()? {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Object(object) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: source.shape(),
            }
            .into());
        };
        let mut charged = None;
        let mut head = None;
        let mut tail = Vec::new();
        let outcome = validate(context, object, |range| {
            if head.is_none() {
                head = Some(range);
                return Ok(ControlFlow::Continue(()));
            }
            model_operation.push_sequence(
                &mut tail,
                &mut charged,
                range,
                FunctionBodySourceError::Allocation,
            )
        })?;
        if outcome.is_break()
            || model_operation
                .retain_capacity(&mut charged, FunctionBodySourceError::ConstructionCapacity)?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        // Validation already proved strict order and separation. Preserve the exact admitted tail.
        let ranges = nonempty::NonEmpty {
            head: head.ok_or(FunctionBodyError::Empty)?,
            tail,
        };
        Ok(ControlFlow::Continue(FunctionBody {
            fields: super::function_body_fields::FunctionBodyFields { ranges },
        }))
    }
}

impl precision_wire_model::BufferedSourceConstruction for FunctionBody {
    type Value = Self;

    fn construct_buffered(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, FunctionBodySourceError> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            model_operation,
            source.node(),
        )
    }
}

impl precision_wire_model::BufferedSourceModel for FunctionBody {
    type Error = FunctionBodySourceError;

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as SourceModel>::classify_source_failure(source)
    }

    fn with_buffered_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(model_operation, source.node(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::ScratchLedger;
    use precision_wire_model::{
        SourceObjectProvider, SourcePosition, SourceProvider, SourceSequenceProvider, SourceVisitor,
    };

    #[test]
    fn function_body_inspection_keeps_order_and_protocol_distinct() {
        use precision_wire_model::{ProjectionError, SourceFailureClass};

        let order = FunctionBodySourceError::NotCanonical(CanonicalSequenceError::NotCanonical {
            position: 2,
        });
        let protocol = FunctionBodySourceError::Members(CollectionSourceError::Producer(
            ProjectionError::ZeroRoot,
        ));
        assert_eq!(
            FunctionBody::classify_source_failure(&order),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            FunctionBody::classify_source_failure(&protocol),
            SourceFailureClass::Operational
        );
        assert!(matches!(
            order,
            FunctionBodySourceError::NotCanonical(CanonicalSequenceError::NotCanonical {
                position: 2
            })
        ));
    }

    #[derive(Debug)]
    struct InvalidRange;

    impl SourceProvider for InvalidRange {
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            if position.value() == 0 {
                precision_wire_model::source_sequence_root(self, visitor)
            } else {
                visitor(SourceNode::Null)
            }
        }
    }

    impl SourceObjectProvider for InvalidRange {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8(RANGES), SourcePosition::new(0))
        }
    }

    impl SourceSequenceProvider for InvalidRange {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(1))
        }
    }

    #[test]
    fn prior_typed_stop_precedes_body_shape_and_visitor() {
        let context = precision_wire_model::SourceContext::refusing();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                FunctionBody::construct_direct(
                    &precision_wire_model::ModelOperation::raw(&context),
                    SourceNode::Null
                ),
                Ok(ControlFlow::Break(()))
            ));
            assert!(matches!(
                FunctionBody::with_source(
                    &precision_wire_model::ModelOperation::raw(&context),
                    SourceNode::Null,
                    &mut |_| panic!("stopped visitor")
                ),
                Ok(Projection::Stopped)
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn nested_replay_keeps_the_range_failure_and_sibling() {
        let ledger = ScratchLedger::default();
        let context = precision_wire_model::SourceContext::charged(&ledger);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let mut failure = None;
            let _ = precision_wire_model::source_object_root(&InvalidRange, &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("body object")
                };
                let view = FunctionBodySource {
                    context,
                    object,
                    capture,
                    failure: RefCell::new(None),
                };
                let projected = precision_wire_model::project(&view, &mut |root| {
                    let WireNode::Object(body) = root else {
                        panic!("body view")
                    };
                    body.visit_members(&mut |_, ranges| {
                        let WireNode::Sequence(ranges) = ranges else {
                            panic!("ranges")
                        };
                        ranges.visit_elements(&mut |_| panic!("invalid range was delivered"))
                    })
                });
                assert!(matches!(projected, Ok(Projection::Stopped)));
                let error = view.failure.into_inner().expect("original range failure");
                assert!(matches!(
                    &error,
                    FunctionBodySourceError::Projected(CollectionSourceError::Element {
                        index: 0,
                        source: FunctionBodyElementError::Range(_)
                    })
                ));
                failure = Some(error);
                ControlFlow::Break(())
            });
            Err::<(), _>(failure.expect("range failure"))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(
                FunctionBodySourceError::Projected(CollectionSourceError::Element {
                    index: 0,
                    source: FunctionBodyElementError::Range(_)
                })
            ))
        ));
        assert_eq!(ledger.retained(), 1);
        drop(sibling);
        assert_eq!(ledger.retained(), 0);
    }
}
