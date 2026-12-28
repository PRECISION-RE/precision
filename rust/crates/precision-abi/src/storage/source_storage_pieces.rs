use std::ops::ControlFlow;

use precision_wire_model::{
    CollectionSourceError, ModelOperation, Projection, SourceConstruction, SourceContext,
    SourceModel, SourceSequence, visit_source_sequence_in,
};

use super::StoragePiece;
use super::storage_piece_traversal::StoragePieceTraversal;
use super::value_storage::{
    StorageFailure, ValueStorageSourceError, retain_storage_failure, validation_failure,
};

#[derive(Debug)]
pub(super) struct SourceStoragePieces<'source, 'operation, 'context, 'account, 'reporter> {
    pub(super) sequence: &'source SourceSequence<'source>,
    pub(super) context: SourceContext<'account>,
    pub(super) operation:
        &'operation ModelOperation<'context, 'account, 'reporter, ValueStorageSourceError>,
    pub(super) capture: &'operation precision_wire_model::TypedFailureCapture,
    pub(super) failure: &'operation StorageFailure,
}

impl StoragePieceTraversal for SourceStoragePieces<'_, '_, '_, '_, '_> {
    type Error = ValueStorageSourceError;

    fn checkpoint(&self) -> Result<ControlFlow<()>, Self::Error> {
        self.context
            .checkpoint()
            .map_err(ValueStorageSourceError::Projection)
    }

    fn visit(
        &self,
        visitor: &mut dyn FnMut(StoragePiece) -> Result<ControlFlow<()>, Self::Error>,
    ) -> Result<Projection, Self::Error> {
        let mut index = 0_usize;
        let projected = visit_source_sequence_in(&self.context, self.sequence, &mut |node| {
            let current = index;
            let Some(next) = index.checked_add(1) else {
                retain_storage_failure(
                    self.capture,
                    self.failure,
                    ValueStorageSourceError::Projection(
                        precision_wire_model::ProjectionError::WorkspaceSizeOverflow,
                    ),
                );
                return Ok(ControlFlow::Break(()));
            };
            index = next;
            // TODO: Admit the indexed mapper, child result and retained failure before their construction.
            let piece = match self.operation.with_child(
                |source| {
                    ValueStorageSourceError::Pieces(CollectionSourceError::Element {
                        index: current,
                        source,
                    })
                },
                |child| StoragePiece::construct_direct(child, node),
            ) {
                Ok(ControlFlow::Continue(piece)) => piece,
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(source) => {
                    retain_storage_failure(self.capture, self.failure, validation_failure(source));
                    return Ok(ControlFlow::Break(()));
                }
            };
            match visitor(piece) {
                Ok(flow) => Ok(flow),
                Err(source) => {
                    retain_storage_failure(self.capture, self.failure, validation_failure(source));
                    Ok::<_, <StoragePiece as SourceModel>::Error>(ControlFlow::Break(()))
                }
            }
        });
        projected.map_err(ValueStorageSourceError::Pieces)
    }
}
