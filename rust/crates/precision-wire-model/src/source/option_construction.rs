use super::{
    BufferedSource, BufferedSourceConstruction, ModelProjectionError, SourceConstruction,
    SourceNode, StagedSource,
};
use std::ops::ControlFlow;

/// Construction of an optional value: the null node is the absent value under every entrance.
impl<T: SourceConstruction> SourceConstruction for Option<T> {
    type Value = Option<T::Value>;

    fn construct_direct(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, Self::Error> {
        if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if matches!(source, SourceNode::Null) {
            return Ok(ControlFlow::Continue(None));
        }
        // TODO: Admit the child mapper and constructed-value handoff.
        let value = operation.with_child(
            |source| ModelProjectionError::Domain { source },
            |child| T::construct_direct(child, source),
        )?;
        if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(value.map_continue(Some))
    }

    fn construct_staged(
        operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: StagedSource<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, ModelProjectionError<Self::Error>> {
        if crate::model_projection_checkpoint::<Self::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if matches!(source.node(), SourceNode::Null) {
            return Ok(ControlFlow::Continue(None));
        }
        // TODO: Admit the child mapper and constructed-value handoff.
        let value = operation.with_child(
            |source: ModelProjectionError<T::Error>| {
                source.map_domain(|source| ModelProjectionError::Domain { source })
            },
            |child| T::construct_staged(child, source),
        )?;
        if crate::model_projection_checkpoint::<Self::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(value.map_continue(Some))
    }

    fn construct_acquired(
        operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, ModelProjectionError<Self::Error>> {
        if crate::model_projection_checkpoint::<Self::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if matches!(source.node(), SourceNode::Null) {
            return Ok(ControlFlow::Continue(None));
        }
        // TODO: Admit the child mapper and constructed-value handoff.
        let value = operation.with_child(
            |source: ModelProjectionError<T::Error>| {
                source.map_domain(|source| ModelProjectionError::Domain { source })
            },
            |child| T::construct_acquired(child, source),
        )?;
        if crate::model_projection_checkpoint::<Self::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(value.map_continue(Some))
    }

    fn construct_missing() -> Option<Self::Value> {
        Some(None)
    }
}

impl<T: BufferedSourceConstruction> BufferedSourceConstruction for Option<T> {
    type Value = Option<T::Value>;

    fn construct_buffered(
        operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<T::Error>>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, Self::Error> {
        if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if matches!(source.node(), SourceNode::Null) {
            return Ok(ControlFlow::Continue(None));
        }
        // TODO: Admit the child mapper and constructed-value handoff.
        let value = operation.with_child(
            |source| ModelProjectionError::Domain { source },
            |child| T::construct_buffered(child, source),
        )?;
        if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(value.map_continue(Some))
    }

    fn construct_buffered_missing() -> Option<Self::Value> {
        Some(None)
    }
}
