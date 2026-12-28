use std::ops::ControlFlow;

use precision_wire_model::{
    ModelOperation, NodeVisitor, Projection, SourceNode, SourceObject, SourceShape,
    SourceShapeError, TypedFailureCapture, WireNode, WireSequence, WireValue,
    checked_workspace_size, try_project_local_source, visit_child_in,
};

use super::source_storage_pieces::SourceStoragePieces;
use super::storage_piece_traversal::StoragePieceTraversal;
use super::value_storage::{
    PIECES_MEMBER, StorageFailure, ValueStorageSourceError, retain_storage_failure,
};

/// Reopens the verified piece sequence after the storage declaration has been checked.
#[derive(Debug)]
pub(super) struct VerifiedStoragePieces<'source, 'operation, 'context, 'account, 'reporter> {
    pub(super) object: &'source SourceObject<'source>,
    pub(super) operation:
        &'operation ModelOperation<'context, 'account, 'reporter, ValueStorageSourceError>,
    pub(super) capture: &'operation TypedFailureCapture,
    pub(super) failure: &'operation StorageFailure,
}

impl WireValue for VerifiedStoragePieces<'_, '_, '_, '_, '_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for VerifiedStoragePieces<'_, '_, '_, '_, '_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        if self.failure.borrow().is_some() {
            return ControlFlow::Break(());
        }
        let context = self.operation.context();
        let projected = (|| -> Result<ControlFlow<()>, ValueStorageSourceError> {
            let bytes = checked_workspace_size(0, &[
                SourceObject::verified_member_path_workspace_bytes(),
                size_of::<[&str; 1]>(),
                size_of::<SourceStoragePieces<'_, '_, '_, '_, '_>>(),
                size_of::<super::StoragePiece>(),
                size_of::<Result<ControlFlow<(), super::StoragePiece>, ValueStorageSourceError>>(),
                size_of::<(usize, SourceNode<'_>)>(),
                size_of::<&ModelOperation<'_, '_, '_, ValueStorageSourceError>>(),
                size_of::<(&Self, &mut NodeVisitor<'_>)>(),
                size_of::<&mut precision_wire_model::SourceVisitor<'_>>(),
                size_of::<Result<Option<Projection>, precision_wire_model::ProjectionError>>(),
                size_of::<Result<Projection, ValueStorageSourceError>>(),
                size_of::<Result<ControlFlow<(), ControlFlow<()>>, ValueStorageSourceError>>(),
            ]).map_err(ValueStorageSourceError::Projection)?;
            let outcome = context.with_local_scratch(
                bytes,
                || {
                    let path = [PIECES_MEMBER];
                    let source = self.object.verified_member_path(&path).ok_or(
                        ValueStorageSourceError::MissingReplay {
                            member: PIECES_MEMBER,
                        },
                    )?;
                    let projected = try_project_local_source(context, &source, &mut |node| {
                        let outcome = match node {
                            SourceNode::Sequence(sequence) => {
                                let pieces = SourceStoragePieces {
                                    sequence,
                                    context: *context,
                                    operation: self.operation,
                                    capture: self.capture,
                                    failure: self.failure,
                                };
                                pieces.visit(&mut |piece| {
                                    Ok(visit_child_in(context, &piece, visitor))
                                })
                            }
                            input => Err(ValueStorageSourceError::ReplayShape(
                                SourceShapeError::Mismatch {
                                    expected: SourceShape::Sequence,
                                    found: input.shape(),
                                },
                            )),
                        };
                        match outcome {
                            Ok(projected) => projected.into(),
                            Err(source) => {
                                retain_storage_failure(self.capture, self.failure, source);
                                ControlFlow::Break(())
                            }
                        }
                    })
                    .map_err(ValueStorageSourceError::Projection)?;
                    let projected = projected.ok_or(ValueStorageSourceError::Projection(
                        precision_wire_model::ProjectionError::MissingScratchCheckpoint,
                    ))?;
                    Ok(projected.into())
                },
                ValueStorageSourceError::Projection,
            )?;
            Ok(outcome.continue_value().unwrap_or(ControlFlow::Break(())))
        })();
        match projected {
            Ok(flow) => flow,
            Err(source) => {
                retain_storage_failure(self.capture, self.failure, source);
                ControlFlow::Break(())
            }
        }
    }
}
