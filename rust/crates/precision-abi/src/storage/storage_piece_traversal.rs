use std::ops::ControlFlow;

use precision_wire_model::Projection;

use super::{StorageError, StoragePiece};

pub(super) trait StoragePieceTraversal {
    type Error: From<StorageError>;

    fn checkpoint(&self) -> Result<ControlFlow<()>, Self::Error>;

    fn visit(
        &self,
        visitor: &mut dyn FnMut(StoragePiece) -> Result<ControlFlow<()>, Self::Error>,
    ) -> Result<Projection, Self::Error>;
}

impl StoragePieceTraversal for [StoragePiece] {
    type Error = StorageError;

    fn checkpoint(&self) -> Result<ControlFlow<()>, Self::Error> {
        Ok(ControlFlow::Continue(()))
    }

    fn visit(
        &self,
        visitor: &mut dyn FnMut(StoragePiece) -> Result<ControlFlow<()>, Self::Error>,
    ) -> Result<Projection, Self::Error> {
        for piece in self {
            if visitor(*piece)?.is_break() {
                return Ok(Projection::Stopped);
            }
        }
        Ok(Projection::Completed)
    }
}
