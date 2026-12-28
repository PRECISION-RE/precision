use std::{cell::RefCell, ops::ControlFlow};

use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelOperation, ModelVisitor,
    NodeVisitor, Projection, ScalarSourceError, SourceConstruction, SourceModel, SourceNode,
    SourceSequence, SourceShape, SourceShapeError, WireNode, WireSequence, WireValue,
    visit_source_sequence_in,
};

use super::super::{IntegerSourceError, validate_canonical_signed_bytes};
use super::IntegerValue;
use super::integer_bytes::{INLINE_CAPACITY, IntegerBytes};

const SIGN_PREFIX_BYTES: usize = 2;

#[cfg(test)]
mod tests;

/// Keep the inline representation until the next validated byte first requires a heap allocation.
fn append_byte<'account>(
    operation: &ModelOperation<'_, 'account, '_, IntegerSourceError>,
    storage: &mut IntegerBytes,
    grant: &mut Option<precision_wire_model::ScratchGrant<'account>>,
    byte: u8,
) -> Result<ControlFlow<()>, IntegerSourceError> {
    let allocation = IntegerSourceError::Allocation;
    match storage {
        IntegerBytes::Inline { bytes, length } => {
            if let Some(slot) = bytes.get_mut(usize::from(*length)) {
                *slot = byte;
                *length += 1;
                return Ok(ControlFlow::Continue(()));
            }
            let mut spilled = Vec::new();
            if operation
                .reserve_sequence(&mut spilled, grant, INLINE_CAPACITY + 1, allocation)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            spilled.extend_from_slice(bytes);
            spilled.push(byte);
            *storage = IntegerBytes::Heap(spilled);
        }
        IntegerBytes::Heap(bytes) => {
            return operation.push_sequence(bytes, grant, byte, allocation);
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Construct the owned representation once. Validate the sign only after every source byte.
impl SourceConstruction for IntegerValue {
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, IntegerSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, IntegerSourceError> {
        let context = operation.context();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let SourceNode::Sequence(sequence) = source else {
            return operation
                .fail(
                    SourceShapeError::Mismatch {
                        expected: SourceShape::Sequence,
                        found: source.shape(),
                    }
                    .into(),
                )
                .map(|_| ControlFlow::Break(()));
        };
        let mut grant = None;
        let mut storage = IntegerBytes::Inline {
            bytes: [0; INLINE_CAPACITY],
            length: 0,
        };
        let mut refused = None;
        let outcome = visit_source_sequence_in(context, sequence, &mut |node| -> Result<
            ControlFlow<()>,
            ScalarSourceError,
        > {
            let ControlFlow::Continue(byte) =
                <u8 as SourceConstruction>::construct_direct(&ModelOperation::raw(context), node)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            match append_byte(operation, &mut storage, &mut grant, byte) {
                Ok(flow) => Ok(flow),
                Err(source) => {
                    refused = Some(source);
                    Ok(ControlFlow::Break(()))
                }
            }
        });
        if let Some(source) = refused {
            return Err(source);
        }
        let outcome = match outcome {
            Ok(projection) => projection,
            Err(source) => {
                return operation
                    .fail(source.into())
                    .map(|_| ControlFlow::Break(()));
            }
        };
        if outcome == Projection::Stopped {
            return Ok(ControlFlow::Break(()));
        }
        if let Err(source) = validate_canonical_signed_bytes(storage.as_slice().iter().copied()) {
            return operation
                .fail(source.into())
                .map(|_| ControlFlow::Break(()));
        }
        if operation
            .retain_capacity(&mut grant, IntegerSourceError::ConstructionCapacity)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Self(storage)))
    }
}

/// The integer as the source spells it: its bytes are replayed from the source on every traversal, so no byte of it
/// is copied and nothing proportional to its length is allocated.
///
/// The view exists only after the whole sequence has been checked, so a traversal cannot meet an invalid byte.
#[derive(Debug)]
struct IntegerSourceView<'source, 'account, 'scope> {
    sequence: &'source SourceSequence<'source>,
    context: ::precision_wire_model::SourceContext<'account>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
    failure: RefCell<Option<IntegerSourceError>>,
}

impl WireValue for IntegerSourceView<'_, '_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for IntegerSourceView<'_, '_, '_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let mut flow = ControlFlow::Continue(());
        let replayed =
            visit_source_sequence_in(&self.context, self.sequence, &mut |node| -> Result<
                ControlFlow<()>,
                ScalarSourceError,
            > {
                let ControlFlow::Continue(byte) = <u8 as SourceConstruction>::construct_direct(
                    &ModelOperation::raw(&self.context),
                    node,
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                flow = visitor(WireNode::Unsigned(u64::from(byte)));
                Ok(flow)
            });
        match replayed {
            Ok(Projection::Completed) => flow,
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(source) => {
                *self.failure.borrow_mut() = match self.capture.capture() {
                    Ok(true) => Some(source.into()),
                    Ok(false) => None,
                    Err(source) => Some(source.into()),
                };
                ControlFlow::Break(())
            }
        }
    }
}

impl SourceModel for IntegerValue {
    type Error = IntegerSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            IntegerSourceError::Shape(_) | IntegerSourceError::Canonical(_) => {
                SourceFailureClass::SemanticRejection
            }
            IntegerSourceError::Sequence(source) => {
                source.classify(<u8 as SourceModel>::classify_source_failure)
            }
            IntegerSourceError::Projection(_)
            | IntegerSourceError::Scratch(_)
            | IntegerSourceError::Allocation(_)
            | IntegerSourceError::ConstructionCapacity(_)
            | IntegerSourceError::UnreportedTypedFailure => SourceFailureClass::Operational,
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            IntegerSourceError::Sequence(source) => source.visit_diagnostics(
                <u8 as SourceModel>::visit_source_failure_diagnostics,
                visitor,
            ),
            IntegerSourceError::Shape(_)
            | IntegerSourceError::Canonical(_)
            | IntegerSourceError::Projection(_)
            | IntegerSourceError::Scratch(_)
            | IntegerSourceError::Allocation(_)
            | IntegerSourceError::ConstructionCapacity(_)
            | IntegerSourceError::UnreportedTypedFailure => Ok(ControlFlow::Continue(())),
        }
    }

    /// Projects the integer without constructing it: every element is checked to be a byte, the minimal sign
    /// prefix is checked from the first two bytes, and the sinks then read the bytes from the source itself.
    fn with_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = operation.context();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Sequence(sequence) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Sequence,
                found: source.shape(),
            }
            .into());
        };
        let validation = context.reserve(
            1,
            (size_of::<[u8; SIGN_PREFIX_BYTES]>()
                + size_of::<usize>()
                + size_of::<precision_wire_model::ScratchGrant<'_>>()) as u64,
        )?;
        let mut prefix = [0_u8; SIGN_PREFIX_BYTES];
        let mut seen = 0_usize;
        let outcome = visit_source_sequence_in(context, sequence, &mut |node| -> Result<
            ControlFlow<()>,
            ScalarSourceError,
        > {
            let ControlFlow::Continue(byte) =
                <u8 as SourceConstruction>::construct_direct(&ModelOperation::raw(context), node)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if let Some(slot) = prefix.get_mut(seen) {
                *slot = byte;
            }
            seen = seen.saturating_add(1);
            Ok(ControlFlow::Continue(()))
        });
        let outcome = match outcome {
            Ok(projection) => projection,
            Err(source) => return operation.fail(source.into()).map(|_| Projection::Stopped),
        };
        if outcome == Projection::Stopped {
            return Ok(Projection::Stopped);
        }
        if let Err(source) = validate_canonical_signed_bytes(prefix.iter().copied().take(seen)) {
            return operation.fail(source.into()).map(|_| Projection::Stopped);
        }
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        drop(validation);
        let visit = |capture: &precision_wire_model::TypedFailureCapture| {
            let view = IntegerSourceView {
                sequence,
                context: *context,
                capture,
                failure: RefCell::new(None),
            };
            let outcome = visitor(&view);
            if let Some(source) = view.failure.into_inner() {
                return Err(source);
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
                size_of::<IntegerSourceView<'_, '_, '_>>(),
                size_of::<Option<precision_wire_model::TypedFailureCapture>>(),
                size_of::<Result<ControlFlow<(), Projection>, Self::Error>>(),
                size_of::<Result<ControlFlow<(), ControlFlow<(), Projection>>, Self::Error>>(),
                size_of_val(&visit),
            ],
        )
        .map_err(projection_error)?;
        let projected =
            operation.with_local_construction(bytes, visit, projection_error, || {
                IntegerSourceError::UnreportedTypedFailure
            })?;
        Ok(projected.continue_value().unwrap_or(Projection::Stopped))
    }
}

impl BufferedSourceConstruction for IntegerValue {
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, IntegerSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, IntegerSourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

impl BufferedSourceModel for IntegerValue {
    type Error = IntegerSourceError;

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
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}
