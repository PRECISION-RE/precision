//! Typed construction of a checked address range from its start and length, validated by the range's own constructor.

use std::ops::ControlFlow;

use precision_decimal_integer::{DecimalSourceError, parse_decimal_text_in};
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, CollectionSourceError,
    ModelOperation, ModelVisitor, Projection, ProjectionError, ScratchGrant, ScratchRefusal,
    SourceConstruction, SourceContext, SourceModel, SourceNode, SourceShape, SourceShapeError,
    TypedFailureBoundaryError, TypedFailureCapture, WireValue, checked_workspace_size,
    projection_checkpoint, visit_source_member_occurrences_in_with_capture,
    with_typed_failure_scope,
};
use thiserror::Error;

use super::{Address, AddressError, AddressRange};

const START: &str = "start";
const LENGTH: &str = "length";

/// One member of an address range refused by its name, its repetition or its own model.
#[derive(Debug, Error)]
pub enum AddressRangeMemberError<E: std::error::Error + 'static> {
    /// Original member-name projection protocol failure.
    #[error("address range member name projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
    /// A member outside the range declaration.
    #[error("unknown address range member of {decoded_bytes} bytes")]
    Unknown {
        /// Decoded byte length of the refused name.
        decoded_bytes: usize,
    },
    /// A declared member appears more than once.
    #[error("address range member {member} repeats")]
    Duplicate {
        /// Declared member name.
        member: &'static str,
    },
    /// The start is not a valid address.
    #[error("address range start is invalid")]
    Start(#[source] E),
    /// The length is not a canonical decimal quantity.
    #[error("address range length is invalid")]
    Length(#[source] DecimalSourceError),
}

/// Source failure of an address range.
#[derive(Debug, Error)]
pub enum AddressRangeSourceError<E: std::error::Error + 'static> {
    /// The source is not an object.
    #[error("invalid address range source representation")]
    Shape(#[from] SourceShapeError),
    /// The members are not the declared pair of valid members.
    #[error("invalid address range members")]
    Members(#[from] CollectionSourceError<AddressRangeMemberError<E>>),
    /// A declared member is absent.
    #[error("address range member {member} is absent")]
    Missing {
        /// Declared member name.
        member: &'static str,
    },
    /// The start and length do not form a range in the 64-bit address space.
    #[error("address range is invalid")]
    Range(#[from] AddressError),
}

/// The refusal of the member producer itself.
fn producer_failure<E: std::error::Error + 'static>(
    source: ProjectionError,
) -> AddressRangeSourceError<E> {
    AddressRangeSourceError::Members(CollectionSourceError::Producer(source))
}

/// Bytes of the frame that holds both members of a range while they are walked.
fn range_frame_bytes<A>() -> Result<u64, ProjectionError>
where
    A: Address + WireValue + SourceConstruction<Value = A>,
{
    let visited =
        size_of::<Result<Projection, CollectionSourceError<AddressRangeMemberError<A::Error>>>>();
    let completed =
        size_of::<Result<ControlFlow<(), AddressRange<A>>, AddressRangeSourceError<A::Error>>>()
            .max(size_of::<
                Result<
                    ControlFlow<(), AddressRange<A>>,
                    TypedFailureBoundaryError<AddressRangeSourceError<A::Error>>,
                >,
            >());
    checked_workspace_size(
        0,
        &[
            size_of::<Option<A>>(),
            size_of::<Option<u64>>(),
            size_of::<usize>(),
            size_of::<TypedFailureCapture>(),
            size_of::<std::cell::RefCell<Option<AddressRangeSourceError<A::Error>>>>(),
            // The member walk ends before its outcome is used to construct the range.
            visited.max(completed),
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<ScratchGrant<'_>>(),
        ],
    )
}

/// The range of the two members the walk found, checked by the range's own constructor.
fn build_range<A>(
    start: Option<A>,
    length: Option<u64>,
) -> Result<AddressRange<A>, AddressRangeSourceError<<A as SourceModel>::Error>>
where
    A: Address + WireValue + SourceConstruction<Value = A>,
{
    let start = start.ok_or(AddressRangeSourceError::Missing { member: START })?;
    let length = length.ok_or(AddressRangeSourceError::Missing { member: LENGTH })?;
    Ok(AddressRange::builder()
        .start(start)
        .length(length)
        .build()?)
}

/// Reads the length member from its decimal text.
fn construct_length<E: std::error::Error + 'static>(
    node: SourceNode<'_>,
    context: &SourceContext<'_>,
) -> Result<ControlFlow<(), u64>, AddressRangeMemberError<E>> {
    let SourceNode::Text(text) = node else {
        return Err(AddressRangeMemberError::Length(DecimalSourceError::from(
            SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: node.shape(),
            },
        )));
    };
    parse_decimal_text_in::<u64>(text, context).map_err(AddressRangeMemberError::Length)
}

/// Constructs the start member under its own charge.
///
/// A refusal of the address is retained in `child_failure` and reads as a stop.
fn construct_start<A>(
    operation: &ModelOperation<'_, '_, '_, AddressRangeSourceError<<A as SourceModel>::Error>>,
    node: SourceNode<'_>,
    index: usize,
    capture: &TypedFailureCapture,
    child_failure: &std::cell::RefCell<Option<AddressRangeSourceError<<A as SourceModel>::Error>>>,
) -> Result<ControlFlow<(), A>, AddressRangeMemberError<A::Error>>
where
    A: Address + WireValue + SourceConstruction<Value = A>,
{
    let context = operation.context();
    let start_bytes = checked_workspace_size(
        0,
        &[
            size_of::<Result<ControlFlow<(), A>, A::Error>>(),
            size_of::<Result<ControlFlow<(), A>, AddressRangeSourceError<A::Error>>>(),
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<ScratchGrant<'_>>(),
        ],
    )
    .map_err(AddressRangeMemberError::Projection)?;
    let start_frame = context.reserve(1, start_bytes);
    if projection_checkpoint()
        .map_err(AddressRangeMemberError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _start_frame =
        start_frame.map_err(|source| AddressRangeMemberError::Projection(source.into()))?;
    match operation.with_child(
        |source| {
            AddressRangeSourceError::Members(CollectionSourceError::Element {
                index,
                source: AddressRangeMemberError::Start(source),
            })
        },
        |child| A::construct_direct(child, node),
    ) {
        Ok(flow) => Ok(flow),
        Err(source) => {
            capture.retain_failure(child_failure, || source, producer_failure::<A::Error>);
            Ok(ControlFlow::Break(()))
        }
    }
}

/// Constructs the range: start and length are constructed, then checked by the range's own constructor.
// TODO: Carry the model operation and indexed child causes through member cleanup.
impl<A> SourceConstruction for AddressRange<A>
where
    A: Address + WireValue + SourceConstruction<Value = A>,
{
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, AddressRangeSourceError<<A as SourceModel>::Error>>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, AddressRangeSourceError<<A as SourceModel>::Error>> {
        let context = operation.context();
        let protocol = producer_failure::<A::Error>;
        if projection_checkpoint().map_err(protocol)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Object(object) = source else {
            return operation
                .fail(
                    SourceShapeError::Mismatch {
                        expected: SourceShape::Object,
                        found: source.shape(),
                    }
                    .into(),
                )
                .map(|_| ControlFlow::Break(()));
        };
        let bytes = range_frame_bytes::<A>().map_err(protocol)?;
        let frame = context.reserve(1, bytes);
        if projection_checkpoint().map_err(protocol)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame.map_err(|source| protocol(source.into()))?;
        let outcome = with_typed_failure_scope(|capture| {
            let mut start: Option<A> = None;
            let mut length: Option<u64> = None;
            let mut index = 0_usize;
            let child_failure = std::cell::RefCell::new(None);
            let visited = visit_source_member_occurrences_in_with_capture(
                context,
                object,
                &mut |name, _occurrence, node| {
                    let current = index;
                    index = index
                        .checked_add(1)
                        .ok_or(AddressRangeMemberError::Projection(
                            ProjectionError::WorkspaceSizeOverflow,
                        ))?;
                    let ControlFlow::Continue(is_start) = name
                        .try_equals_in(START, context)
                        .map_err(AddressRangeMemberError::Projection)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    if is_start {
                        if start.is_some() {
                            return Err(AddressRangeMemberError::Duplicate { member: START });
                        }
                        let ControlFlow::Continue(value) =
                            construct_start(operation, node, current, capture, &child_failure)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        start = Some(value);
                    } else if match name
                        .try_equals_in(LENGTH, context)
                        .map_err(AddressRangeMemberError::Projection)?
                    {
                        ControlFlow::Continue(matched) => matched,
                        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                    } {
                        if length.is_some() {
                            return Err(AddressRangeMemberError::Duplicate { member: LENGTH });
                        }
                        let ControlFlow::Continue(value) =
                            construct_length::<A::Error>(node, context)?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        length = Some(value);
                    } else {
                        return Err(AddressRangeMemberError::Unknown {
                            decoded_bytes: name.utf8_len(),
                        });
                    }
                    Ok(ControlFlow::Continue(()))
                },
                capture,
            );
            if let Some(source) = child_failure.into_inner() {
                return Err(source);
            }
            if visited? == Projection::Stopped {
                return Ok(ControlFlow::Break(()));
            }
            Ok(ControlFlow::Continue(build_range(start, length)?))
        })
        .map_err(|source| match source {
            TypedFailureBoundaryError::Operation(source) => source,
            TypedFailureBoundaryError::Unreported => {
                protocol(ProjectionError::UnreportedTypedFailure)
            }
        });
        let outcome =
            outcome.or_else(|source| operation.fail(source).map(|_| ControlFlow::Break(())));
        drop(frame);
        if outcome.is_ok() && projection_checkpoint().map_err(protocol)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        outcome
    }
}

impl<A> SourceModel for AddressRange<A>
where
    A: Address + WireValue + SourceConstruction<Value = A>,
{
    type Error = AddressRangeSourceError<<A as SourceModel>::Error>;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            AddressRangeSourceError::Shape(_)
            | AddressRangeSourceError::Missing { .. }
            | AddressRangeSourceError::Range(_) => SourceFailureClass::SemanticRejection,
            AddressRangeSourceError::Members(source) => source.classify(|member| match member {
                AddressRangeMemberError::Projection(_) => SourceFailureClass::Operational,
                AddressRangeMemberError::Unknown { .. }
                | AddressRangeMemberError::Duplicate { .. } => {
                    SourceFailureClass::SemanticRejection
                }
                AddressRangeMemberError::Start(source) => A::classify_source_failure(source),
                AddressRangeMemberError::Length(source) => source.classify(),
            }),
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            AddressRangeSourceError::Shape(_)
            | AddressRangeSourceError::Missing { .. }
            | AddressRangeSourceError::Range(_) => Ok(ControlFlow::Continue(())),
            AddressRangeSourceError::Members(source) => source.visit_diagnostics(
                |member, visitor| match member {
                    AddressRangeMemberError::Start(source) => {
                        A::visit_source_failure_diagnostics(source, visitor)
                    }
                    AddressRangeMemberError::Length(source) => source.visit_diagnostics(visitor),
                    AddressRangeMemberError::Projection(_)
                    | AddressRangeMemberError::Unknown { .. }
                    | AddressRangeMemberError::Duplicate { .. } => Ok(ControlFlow::Continue(())),
                },
                visitor,
            ),
        }
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

impl<A> BufferedSourceConstruction for AddressRange<A>
where
    A: Address + WireValue + SourceConstruction<Value = A>,
{
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, AddressRangeSourceError<<A as SourceModel>::Error>>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, AddressRangeSourceError<<A as SourceModel>::Error>> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

impl<A> BufferedSourceModel for AddressRange<A>
where
    A: Address + WireValue + SourceConstruction<Value = A>,
{
    type Error = AddressRangeSourceError<<A as SourceModel>::Error>;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as BufferedSourceConstruction>::construct_buffered(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileOffset;
    use precision_wire_model::{ProjectionError, SourceFailureClass};

    #[test]
    fn range_inspection_distinguishes_missing_member_and_protocol() {
        let missing = AddressRangeSourceError::<DecimalSourceError>::Missing { member: START };
        let protocol = AddressRangeSourceError::<DecimalSourceError>::Members(
            CollectionSourceError::Producer(ProjectionError::ZeroRoot),
        );
        assert_eq!(
            AddressRange::<FileOffset>::classify_source_failure(&missing),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            AddressRange::<FileOffset>::classify_source_failure(&protocol),
            SourceFailureClass::Operational
        );
    }
}
