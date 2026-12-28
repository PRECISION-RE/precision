use std::ops::ControlFlow;

use precision_wire_model::{Projection, SourceContext};

use super::StoragePiece;
use super::storage_piece_traversal::StoragePieceTraversal;
use super::value_storage::ValueStorageSourceError;

/// Already admitted storage pieces traversed under the original source checkpoint.
pub(super) struct CheckedStoragePieces<'pieces, 'account> {
    pub(super) pieces: &'pieces [StoragePiece],
    pub(super) context: &'pieces SourceContext<'account>,
}

impl StoragePieceTraversal for CheckedStoragePieces<'_, '_> {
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
        for piece in self.pieces {
            if self.checkpoint()?.is_break() || visitor(*piece)?.is_break() {
                return Ok(Projection::Stopped);
            }
        }
        Ok(Projection::Completed)
    }
}
