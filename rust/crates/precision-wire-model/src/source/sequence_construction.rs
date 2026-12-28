use std::ops::ControlFlow;

use super::construct_model_value::construct_value_in_context;
use super::{
    Buffered, BufferedSource, BufferedSourceConstruction, ScratchGrant, SequenceModelError,
    SourceConstruction, SourceNode, SourceShape, SourceShapeError,
    visit_source_element_occurrences_in,
};

/// Construction of a sequence: every element is constructed once, in input order, through its own entrance.
impl<T: SourceConstruction> SourceConstruction for Vec<T> {
    type Value = Vec<T::Value>;

    fn construct_direct(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, Self::Error> {
        let mut charged = None;
        let mut values = Vec::new();
        // TODO: Transfer each indexed construction failure before its local grants retire.
        let outcome = extend_in_context::<T>(operation, source, &mut values, &mut charged);
        let outcome = match outcome {
            Err(source) => return operation.fail(source).map(|_| ControlFlow::Break(())),
            outcome => outcome?,
        };
        if outcome.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if operation
            .retain_capacity(&mut charged, SequenceModelError::ConstructionCapacity)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(values))
    }
}

/// Constructs every source element while the caller retains the vector's capacity grant.
/// The caller owns the capacity grant and determines its retention scope.
///
/// # Errors
/// Preserves the sequence shape, original element and scratch refusal.
pub fn extend_source_sequence<'account, T: SourceConstruction>(
    context: &crate::SourceContext<'account>,
    source: SourceNode<'_>,
    values: &mut Vec<T::Value>,
    charged: &mut Option<ScratchGrant<'account>>,
) -> Result<ControlFlow<()>, SequenceModelError<T::Error>> {
    extend_in_context::<T>(
        &crate::ModelOperation::raw(context),
        source,
        values,
        charged,
    )
}

fn extend_in_context<'account, T: SourceConstruction>(
    operation: &crate::ModelOperation<'_, 'account, '_, SequenceModelError<T::Error>>,
    source: SourceNode<'_>,
    values: &mut Vec<T::Value>,
    charged: &mut Option<ScratchGrant<'account>>,
) -> Result<ControlFlow<()>, SequenceModelError<T::Error>> {
    let authority = operation.construction_context();
    let context = authority.context();
    if crate::projection_checkpoint()
        .map_err(|source| {
            SequenceModelError::Elements(super::CollectionSourceError::Producer(source))
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let SourceNode::Sequence(sequence) = source else {
        return Err(SourceShapeError::Mismatch {
            expected: SourceShape::Sequence,
            found: source.shape(),
        }
        .into());
    };
    let mut refused = None;
    let visited = visit_source_element_occurrences_in(context, sequence, &mut |occurrence, _| {
        let ControlFlow::Continue(value) =
            construct_value_in_context::<T, _>(authority, &occurrence)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        match operation.push_sequence(values, charged, value, SequenceModelError::Allocation) {
            Ok(flow) => Ok(flow),
            Err(refusal) => {
                refused = Some(refusal);
                Ok(ControlFlow::Break(()))
            }
        }
    });
    if let Some(refusal) = refused {
        return Err(refusal);
    }
    Ok(visited?.into())
}

/// The buffered construction of a sequence constructs its elements through their buffered entrance.
impl<T: BufferedSourceConstruction> BufferedSourceConstruction for Vec<T> {
    type Value = Vec<T::Value>;

    fn construct_buffered(
        operation: &crate::ModelOperation<'_, '_, '_, <Self as crate::BufferedSourceModel>::Error>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, Self::Error> {
        <Vec<Buffered<T>> as SourceConstruction>::construct_direct(operation, source.node())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prior_typed_stop_precedes_sequence_shape_validation() {
        let context = crate::SourceContext::refusing();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                Vec::<u8>::construct_direct(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Null
                ),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
