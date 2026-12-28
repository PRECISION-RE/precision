//! Streamed set assertion: the members are constructed in strictly increasing order, the extent is constructed,
//! and the validated assertion is projected member by member, without materializing the set.

use std::cell::RefCell;
use std::fmt;
use std::ops::ControlFlow;

use precision_wire_model::{
    CanonicalSequence, CanonicalSequenceError, CollectionSourceError, ConstructionContext,
    MemberVisitor, ModelOperation, ModelVisitor, NodeVisitor, Projection, SourceConstruction,
    SourceModel, SourceNode, SourceObject, SourceSequence, SourceShape, SourceShapeError, WireNode,
    WireObject, WireSequence, WireText, WireValue, visit_child_in,
    visit_source_member_occurrences_in, visit_source_sequence_in,
};
use thiserror::Error;

use super::SetAssertion;
use super::SetExtent;

const MEMBERS: &str = "members";
const EXTENT: &str = "extent";

/// One member of a set assertion refused by its name, its repetition or its own model.
#[derive(Debug, Error)]
pub enum SetAssertionMemberError<E: std::error::Error + 'static> {
    /// A member outside the declaration.
    #[error("unknown set assertion member of {decoded_bytes} bytes")]
    Unknown {
        /// Decoded byte length of the refused name.
        decoded_bytes: usize,
    },
    /// A declared member appears more than once.
    #[error("set assertion member {member} repeats")]
    Duplicate {
        /// Declared member name.
        member: &'static str,
    },
    /// The members are not a sequence.
    #[error("set assertion members are not a sequence")]
    MembersShape(#[source] SourceShapeError),
    /// A member is invalid, or the members sequence protocol failed.
    #[error("set assertion members are invalid")]
    Members(#[source] CollectionSourceError<E>),
    /// The extent is not a valid set extent.
    #[error("set assertion extent is invalid")]
    Extent(#[source] <SetExtent as SourceModel>::Error),
    /// The pass refused the scratch that retaining the members needs.
    #[error("set assertion source scratch refused")]
    Scratch(#[from] ::precision_wire_model::ScratchRefusal),
    /// Original projection protocol failure.
    #[error("set assertion projection failed")]
    Projection(#[from] ::precision_wire_model::ProjectionError),
}

/// Source failure of a set assertion.
#[derive(Debug, Error)]
pub enum SetAssertionSourceError<E: std::error::Error + 'static> {
    /// Original projection protocol failure.
    #[error("set assertion projection failed")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// A claimed typed stop did not return its original cause.
    #[error("set assertion typed stop has no returned cause")]
    UnreportedTypedFailure,
    /// The allocator refused the admitted member storage.
    #[error("set member allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The construction destination could not receive the member storage.
    #[error("set member capacity transfer failed")]
    ConstructionCapacity(#[from] precision_wire_model::ConstructionCapacityError),
    /// The source is not an object.
    #[error("invalid set assertion source representation")]
    Shape(#[from] SourceShapeError),
    /// The members are not the declared pair of valid members.
    #[error("invalid set assertion members")]
    Members(#[from] CollectionSourceError<SetAssertionMemberError<E>>),
    /// A declared member is absent.
    #[error("set assertion member {member} is absent")]
    Missing {
        /// Declared member name.
        member: &'static str,
    },
    /// The members are not in strictly increasing order, with no repeated member.
    #[error("set assertion members are out of canonical order")]
    NotCanonical(#[from] CanonicalSequenceError),
    /// A validated member failed while it was projected; validation admitted it, so this is a protocol fault.
    #[error("set assertion member failed while projected")]
    Projected(#[source] CollectionSourceError<E>),
    /// The extent failed while it was projected; validation admitted it, so this is a protocol fault.
    #[error("set assertion extent failed while projected")]
    Extent(#[source] <SetExtent as SourceModel>::Error),
    /// The pass refused the scratch that retaining the members needs.
    #[error("set assertion source scratch refused")]
    Scratch(#[from] ::precision_wire_model::ScratchRefusal),
}

/// Visits every typed member before the caller reports any ordering error.
fn validate<T>(
    scope: ConstructionContext<'_, '_, '_>,
    object: &SourceObject<'_>,
    mut admit: impl FnMut(
        T,
    )
        -> Result<ControlFlow<()>, SetAssertionSourceError<<T as SourceModel>::Error>>,
) -> Result<ControlFlow<(), SetExtent>, SetAssertionSourceError<<T as SourceModel>::Error>>
where
    T: Ord + WireValue + SourceConstruction<Value = T>,
{
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut members_seen = false;
    let mut extent_seen = false;
    let context = scope.context();
    let mut refused = None;
    let mut extent = None;
    let outcome =
        visit_source_member_occurrences_in(context, object, &mut |name, _occurrence, node| {
            let members_match = match name.try_equals_in(MEMBERS, context)? {
                ControlFlow::Continue(matches) => matches,
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            };
            if members_match {
                if members_seen {
                    return Err(SetAssertionMemberError::Duplicate { member: MEMBERS });
                }
                members_seen = true;
                let SourceNode::Sequence(sequence) = node else {
                    return Err(SetAssertionMemberError::MembersShape(
                        SourceShapeError::Mismatch {
                            expected: SourceShape::Sequence,
                            found: node.shape(),
                        },
                    ));
                };
                let projection = visit_source_sequence_in(context, sequence, &mut |element| {
                    let ControlFlow::Continue(member) =
                        <T as SourceConstruction>::construct_direct(
                            &ModelOperation::raw_construction(scope),
                            element,
                        )?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    match admit(member) {
                        Ok(flow) => Ok::<_, <T as SourceModel>::Error>(flow),
                        Err(source) => {
                            refused = Some(source);
                            Ok(ControlFlow::Break(()))
                        }
                    }
                })
                .map_err(SetAssertionMemberError::Members)?;
                if projection == Projection::Stopped {
                    return Ok(ControlFlow::Break(()));
                }
            } else if match name.try_equals_in(EXTENT, context)? {
                ControlFlow::Continue(matches) => matches,
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            } {
                if extent_seen {
                    return Err(SetAssertionMemberError::Duplicate { member: EXTENT });
                }
                extent_seen = true;
                let ControlFlow::Continue(value) =
                    <SetExtent as SourceConstruction>::construct_direct(
                        &precision_wire_model::ModelOperation::raw(context),
                        node,
                    )
                    .map_err(SetAssertionMemberError::Extent)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                extent = Some(value);
            } else {
                return Err(SetAssertionMemberError::Unknown {
                    decoded_bytes: name.utf8_len(),
                });
            }
            Ok(ControlFlow::Continue(()))
        });
    if let Some(refusal) = refused {
        return Err(refusal);
    }
    if outcome? == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    if !members_seen {
        return Err(SetAssertionSourceError::Missing { member: MEMBERS });
    }
    if !extent_seen {
        return Err(SetAssertionSourceError::Missing { member: EXTENT });
    }
    let extent = extent.ok_or(SetAssertionSourceError::Missing { member: EXTENT })?;
    Ok(ControlFlow::Continue(extent))
}

/// Borrowed sequence of the validated members, projected element by element.
struct MembersSource<'source, 'scope, T: SourceModel> {
    context: ::precision_wire_model::SourceContext<'source>,
    sequence: &'source SourceSequence<'source>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: &'scope RefCell<Option<SetAssertionSourceError<<T as SourceModel>::Error>>>,
}

impl<T: SourceModel> fmt::Debug for MembersSource<'_, '_, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MembersSource")
            .finish_non_exhaustive()
    }
}

impl<T: SourceModel + WireValue> WireValue for MembersSource<'_, '_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl<T: SourceModel + WireValue> WireSequence for MembersSource<'_, '_, T> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let projected = visit_source_sequence_in(&self.context, self.sequence, &mut |element| {
            let mut flow = ControlFlow::Continue(());
            let outcome = <T as SourceModel>::with_source(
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
                Err(source) => Err(source),
            }
        });
        match projected {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(error) => {
                self.capture.retain_failure(
                    self.failure,
                    || SetAssertionSourceError::Projected(error),
                    SetAssertionSourceError::Projection,
                );
                ControlFlow::Break(())
            }
        }
    }
}

/// Borrowed view of the validated assertion: the members, then the extent, in their canonical order.
struct SetAssertionSource<'source, 'scope, T: SourceModel> {
    context: ::precision_wire_model::SourceContext<'source>,
    object: &'source SourceObject<'source>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: RefCell<Option<SetAssertionSourceError<<T as SourceModel>::Error>>>,
}

impl<T: SourceModel> fmt::Debug for SetAssertionSource<'_, '_, T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SetAssertionSource")
            .finish_non_exhaustive()
    }
}

impl<T: SourceModel + WireValue> WireValue for SetAssertionSource<'_, '_, T> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Object(self))
    }
}

impl<T: SourceModel + WireValue> WireObject for SetAssertionSource<'_, '_, T> {
    fn visit_members(&self, visitor: &mut MemberVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        // The canonical order is members, then extent, whatever the source order was.
        for wanted in [MEMBERS, EXTENT] {
            let projected = visit_source_member_occurrences_in(
                &self.context,
                self.object,
                &mut |name,
                      _occurrence,
                      node|
                 -> Result<
                    ControlFlow<()>,
                    SetAssertionMemberError<<T as SourceModel>::Error>,
                > {
                    let matches = match name.try_equals_in(wanted, &self.context)? {
                        ControlFlow::Continue(matches) => matches,
                        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                    };
                    if !matches {
                        return Ok(ControlFlow::Continue(()));
                    }
                    if wanted == MEMBERS {
                        let SourceNode::Sequence(sequence) = node else {
                            return Ok(ControlFlow::Break(()));
                        };
                        if precision_wire_model::projection_checkpoint()?.is_break() {
                            return Ok(ControlFlow::Break(()));
                        }
                        let _members = match self.context.reserve(
                            1,
                            (size_of::<MembersSource<'_, '_, T>>()
                                + size_of::<precision_wire_model::ScratchGrant<'_>>())
                                as u64,
                        ) {
                            Ok(grant) => grant,
                            Err(source) => {
                                self.capture.retain_failure(
                                    &self.failure,
                                    || SetAssertionSourceError::Scratch(source),
                                    SetAssertionSourceError::Projection,
                                );
                                return Ok(ControlFlow::Break(()));
                            }
                        };
                        let members = MembersSource::<T> {
                            context: self.context,
                            sequence,
                            capture: self.capture,
                            failure: &self.failure,
                        };
                        let flow = visitor(WireText::Utf8(MEMBERS), WireNode::Sequence(&members));
                        if self.failure.borrow().is_some() {
                            return Ok(ControlFlow::Break(()));
                        }
                        return Ok(flow);
                    }
                    let mut flow = ControlFlow::Continue(());
                    let outcome = <SetExtent as SourceModel>::with_source(
                        &precision_wire_model::ModelOperation::raw(&self.context),
                        node,
                        &mut |view: &dyn WireValue| {
                            flow = visit_child_in(&self.context, view, &mut |child| {
                                visitor(WireText::Utf8(EXTENT), child)
                            });
                            flow
                        },
                    );
                    match outcome {
                        Ok(Projection::Completed) => Ok(flow),
                        Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
                        Err(error) => {
                            self.capture.retain_failure(
                                &self.failure,
                                || SetAssertionSourceError::Extent(error),
                                SetAssertionSourceError::Projection,
                            );
                            Ok(ControlFlow::Break(()))
                        }
                    }
                },
            );
            match projected {
                Ok(Projection::Completed) => {}
                Ok(Projection::Stopped) => return ControlFlow::Break(()),
                Err(error) => {
                    self.capture.retain_failure(
                        &self.failure,
                        || SetAssertionSourceError::Members(error),
                        SetAssertionSourceError::Projection,
                    );
                    return ControlFlow::Break(());
                }
            }
        }
        ControlFlow::Continue(())
    }

    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        for wanted in [MEMBERS, EXTENT] {
            let projected = visit_source_member_occurrences_in(
                &self.context,
                self.object,
                &mut |name, _, node| {
                    let ControlFlow::Continue(matches) =
                        name.try_equals_in(wanted, &self.context)?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    if !matches {
                        return Ok(ControlFlow::Continue(()));
                    }
                    let project = |root: &mut NodeVisitor<'_>| {
                        if wanted == MEMBERS {
                            let SourceNode::Sequence(sequence) = node else {
                                return ControlFlow::Break(());
                            };
                            precision_wire_model::project_represented_sequence(
                                &self.context,
                                self.capture,
                                &self.failure,
                                SetAssertionSourceError::Projection,
                                SetAssertionSourceError::Scratch,
                                || MembersSource::<T> {
                                    context: self.context,
                                    sequence,
                                    capture: self.capture,
                                    failure: &self.failure,
                                },
                                root,
                            )
                        } else {
                            match <SetExtent as SourceModel>::with_source(
                                &precision_wire_model::ModelOperation::raw(&self.context),
                                node,
                                &mut |view| visit_child_in(&self.context, view, root),
                            ) {
                                Ok(Projection::Completed) => ControlFlow::Continue(()),
                                Ok(Projection::Stopped) => ControlFlow::Break(()),
                                Err(source) => {
                                    self.capture.retain_failure(
                                        &self.failure,
                                        || SetAssertionSourceError::Extent(source),
                                        SetAssertionSourceError::Projection,
                                    );
                                    ControlFlow::Break(())
                                }
                            }
                        }
                    };
                    Ok::<_, SetAssertionMemberError<<T as SourceModel>::Error>>(
                        precision_wire_model::visit_represented_value(
                            &self.context,
                            WireText::Utf8(wanted),
                            self.capture,
                            &self.failure,
                            SetAssertionSourceError::Projection,
                            SetAssertionSourceError::Scratch,
                            project,
                            visitor,
                        ),
                    )
                },
            );
            match projected {
                Ok(Projection::Completed) => {}
                Ok(Projection::Stopped) => return ControlFlow::Break(()),
                Err(source) => {
                    self.capture.retain_failure(
                        &self.failure,
                        || SetAssertionSourceError::Members(source),
                        SetAssertionSourceError::Projection,
                    );
                    return ControlFlow::Break(());
                }
            }
        }
        ControlFlow::Continue(())
    }
}

impl<T> SourceModel for SetAssertion<T>
where
    T: Ord + WireValue + SourceConstruction<Value = T>,
{
    type Error = SetAssertionSourceError<<T as SourceModel>::Error>;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            SetAssertionSourceError::Shape(_)
            | SetAssertionSourceError::Missing { .. }
            | SetAssertionSourceError::NotCanonical(_) => SourceFailureClass::SemanticRejection,
            SetAssertionSourceError::Members(source) => source.classify(|member| match member {
                SetAssertionMemberError::Unknown { .. }
                | SetAssertionMemberError::Duplicate { .. }
                | SetAssertionMemberError::MembersShape(_) => SourceFailureClass::SemanticRejection,
                SetAssertionMemberError::Members(source) => {
                    source.classify(T::classify_source_failure)
                }
                SetAssertionMemberError::Extent(source) => {
                    SetExtent::classify_source_failure(source)
                }
                SetAssertionMemberError::Scratch(_) | SetAssertionMemberError::Projection(_) => {
                    SourceFailureClass::Operational
                }
            }),
            SetAssertionSourceError::Projected(_) | SetAssertionSourceError::Extent(_) => {
                SourceFailureClass::Unknown
            }
            SetAssertionSourceError::Projection(_)
            | SetAssertionSourceError::Allocation(_)
            | SetAssertionSourceError::ConstructionCapacity(_)
            | SetAssertionSourceError::UnreportedTypedFailure
            | SetAssertionSourceError::Scratch(_) => SourceFailureClass::Operational,
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            SetAssertionSourceError::Members(source) => source.visit_diagnostics(
                |member, visitor| match member {
                    SetAssertionMemberError::Members(source) => {
                        source.visit_diagnostics(T::visit_source_failure_diagnostics, visitor)
                    }
                    SetAssertionMemberError::Extent(source) => {
                        SetExtent::visit_source_failure_diagnostics(source, visitor)
                    }
                    SetAssertionMemberError::Unknown { .. }
                    | SetAssertionMemberError::Duplicate { .. }
                    | SetAssertionMemberError::MembersShape(_)
                    | SetAssertionMemberError::Scratch(_)
                    | SetAssertionMemberError::Projection(_) => Ok(ControlFlow::Continue(())),
                },
                visitor,
            ),
            SetAssertionSourceError::Projected(source) => {
                source.visit_diagnostics(T::visit_source_failure_diagnostics, visitor)
            }
            SetAssertionSourceError::Extent(source) => {
                SetExtent::visit_source_failure_diagnostics(source, visitor)
            }
            SetAssertionSourceError::Projection(_)
            | SetAssertionSourceError::Allocation(_)
            | SetAssertionSourceError::ConstructionCapacity(_)
            | SetAssertionSourceError::UnreportedTypedFailure
            | SetAssertionSourceError::Shape(_)
            | SetAssertionSourceError::Missing { .. }
            | SetAssertionSourceError::NotCanonical(_)
            | SetAssertionSourceError::Scratch(_) => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = model_operation.context();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Object(object) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: source.shape(),
            }
            .into());
        };
        let mut order = CanonicalSequence::new();
        let scope = ModelOperation::<Self::Error>::raw(context).construction_context();
        if validate::<T>(scope, object, |member| {
            order.admit(member);
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(Projection::Stopped);
        }
        order.finish()?;
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let operation = |capture: &precision_wire_model::TypedFailureCapture| {
            let view = SetAssertionSource::<T> {
                context: *context,
                object,
                capture,
                failure: RefCell::new(None),
            };
            let outcome = visitor(&view);
            if let Some(error) = view.failure.into_inner() {
                return Err(error);
            }
            if precision_wire_model::projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            Ok(ControlFlow::Continue(outcome.into()))
        };
        let projection_error = |source| match source {
            precision_wire_model::ProjectionError::Scratch(source) => source.into(),
            source => source.into(),
        };
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<SetAssertionSource<'_, '_, T>>(),
                size_of::<Option<precision_wire_model::TypedFailureCapture>>(),
                size_of::<Result<ControlFlow<(), Projection>, Self::Error>>(),
                size_of::<Result<ControlFlow<(), ControlFlow<(), Projection>>, Self::Error>>(),
                size_of_val(&operation),
            ],
        )
        .map_err(projection_error)?;
        let projected =
            model_operation.with_local_construction(bytes, operation, projection_error, || {
                SetAssertionSourceError::UnreportedTypedFailure
            })?;
        Ok(projected.continue_value().unwrap_or(Projection::Stopped))
    }
}

impl<T> precision_wire_model::BufferedSourceModel for SetAssertion<T>
where
    T: Ord + WireValue + SourceConstruction<Value = T>,
{
    type Error = SetAssertionSourceError<<T as SourceModel>::Error>;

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
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(model_operation, source.node(), visitor)
    }
}

/// Streamed construction: the validated members are the owned set, and the extent is its own.
impl<T> precision_wire_model::SourceConstruction for SetAssertion<T>
where
    T: Ord + WireValue + SourceConstruction<Value = T>,
{
    type Value = Self;

    fn construct_direct(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, SetAssertionSourceError<<T as SourceModel>::Error>> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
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
        let mut members = Vec::new();
        let mut order = CanonicalSequence::new();
        let ControlFlow::Continue(extent) =
            validate::<T>(model_operation.construction_context(), object, |member| {
                // The previous element already lives in the admitted vector.
                order.admit_related((), |(), ()| {
                    members.last().is_some_and(|last| last < &member)
                });
                model_operation.push_sequence(
                    &mut members,
                    &mut charged,
                    member,
                    SetAssertionSourceError::Allocation,
                )
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        order.finish()?;
        if model_operation
            .retain_capacity(&mut charged, SetAssertionSourceError::ConstructionCapacity)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(SetAssertion::from_canonical(
            members, extent,
        )))
    }
}

impl<T> precision_wire_model::BufferedSourceConstruction for SetAssertion<T>
where
    T: Ord + WireValue + SourceConstruction<Value = T>,
{
    type Value = Self;

    fn construct_buffered(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, SetAssertionSourceError<<T as SourceModel>::Error>> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            model_operation,
            source.node(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_inspection_distinguishes_order_and_producer_failures() {
        use precision_wire_model::{ProjectionError, SourceFailureClass};

        let order = SetAssertionSourceError::<<u8 as SourceModel>::Error>::NotCanonical(
            CanonicalSequenceError::NotCanonical { position: 4 },
        );
        let protocol = SetAssertionSourceError::<<u8 as SourceModel>::Error>::Members(
            CollectionSourceError::Producer(ProjectionError::ZeroRoot),
        );
        assert_eq!(
            SetAssertion::<u8>::classify_source_failure(&order),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            SetAssertion::<u8>::classify_source_failure(&protocol),
            SourceFailureClass::Operational
        );
    }

    #[test]
    fn diagnostic_traversal_preserves_nested_member_occurrences() {
        let mut source = SetAssertionSourceError::Members(CollectionSourceError::Element {
            index: 1,
            source: SetAssertionMemberError::Members(CollectionSourceError::Element {
                index: 3,
                source: precision_wire_model::ScalarSourceError::Shape(
                    SourceShapeError::Mismatch {
                        expected: SourceShape::Number,
                        found: SourceShape::Null,
                    },
                ),
            }),
        });
        let mut visitor = |_| panic!("scalar shape failure owns no diagnostic custody");
        assert!(
            SetAssertion::<u8>::visit_source_failure_diagnostics(&mut source, &mut visitor)
                .unwrap()
                .is_continue()
        );
        assert!(matches!(
            source,
            SetAssertionSourceError::Members(CollectionSourceError::Element {
                index: 1,
                source: SetAssertionMemberError::Members(CollectionSourceError::Element {
                    index: 3,
                    ..
                })
            })
        ));
    }
    use crate::test_support::ScratchLedger;
    use precision_wire_model::{
        SourceObjectProvider, SourcePosition, SourceProvider, SourceSequenceProvider, SourceVisitor,
    };

    #[derive(Debug)]
    struct InvalidMember;

    impl SourceProvider for InvalidMember {
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            if position.value() == 0 {
                precision_wire_model::source_sequence_root(self, visitor)
            } else {
                visitor(SourceNode::Text(WireText::Utf8("invalid")))
            }
        }
    }

    impl SourceObjectProvider for InvalidMember {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8(MEMBERS), SourcePosition::new(0))
        }
    }

    impl SourceSequenceProvider for InvalidMember {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(SourcePosition::new(1))
        }
    }

    #[test]
    fn nested_member_replay_preserves_the_indexed_error() {
        let ledger = ScratchLedger::default();
        let context = precision_wire_model::SourceContext::charged(&ledger);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let mut failure = None;
            let _ = precision_wire_model::source_object_root(&InvalidMember, &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("assertion object")
                };
                let view = SetAssertionSource::<u8> {
                    context,
                    object,
                    capture,
                    failure: RefCell::new(None),
                };
                let projection = precision_wire_model::project(&view, &mut |root| {
                    let WireNode::Object(object) = root else {
                        panic!("assertion view")
                    };
                    object.visit_members(&mut |_, member| {
                        let WireNode::Sequence(members) = member else {
                            panic!("members")
                        };
                        members.visit_elements(&mut |_| panic!("invalid member was delivered"))
                    })
                });
                assert!(matches!(projection, Ok(Projection::Stopped)));
                failure = view.failure.into_inner();
                ControlFlow::Break(())
            });
            Err::<(), _>(failure.expect("member replay failure"))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(
                SetAssertionSourceError::Projected(CollectionSourceError::Element {
                    index: 0,
                    source: precision_wire_model::ScalarSourceError::Shape(
                        SourceShapeError::Mismatch {
                            expected: SourceShape::Number,
                            found: SourceShape::Text,
                        }
                    ),
                })
            ))
        ));
        assert_eq!(ledger.retained(), 1);
        drop(sibling);
        assert_eq!(ledger.retained(), 0);
    }
}
