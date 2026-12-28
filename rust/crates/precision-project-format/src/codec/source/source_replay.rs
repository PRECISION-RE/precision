use std::ops::ControlFlow;

use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    AcquiredSourcePosition, SourcePosition, SourceProvider, SourceValue, SourceVisitor,
};

use super::source_cursor::SourceCursor;

impl<A: ResourceAdmission + ?Sized> SourceProvider for SourceCursor<'_, '_, '_, '_, A> {
    fn visit_staged_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
        let ControlFlow::Continue(mut cursor) =
            SourceCursor::new(self.traversal, position.value())?
        else {
            return Ok(ControlFlow::Break(()));
        };
        cursor.consumed_depth = self.consumed_depth + 1;
        cursor.representation = self.representation;
        cursor.visit_staged_source_root(visitor)
    }

    fn check_buffered_container(
        &self,
    ) -> Result<ControlFlow<()>, precision_wire_model::BufferedSourceError> {
        Ok(self
            .traversal
            .check_buffered_depth(self.offset, self.consumed_depth + 1))
    }

    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::BufferedSourceError> {
        let ControlFlow::Continue(mut cursor) =
            SourceCursor::new(self.traversal, position.value())?
        else {
            return Ok(ControlFlow::Break(()));
        };
        cursor.consumed_depth = self.consumed_depth + 1;
        cursor.representation = self.representation;
        cursor.visit_buffered_source_root(visitor)
    }

    fn visit_acquired_source_position(
        &self,
        acquired: AcquiredSourcePosition<'_>,
        visitor: &mut SourceVisitor<'_>,
    ) -> Option<Result<ControlFlow<()>, precision_wire_model::BufferedSourceError>> {
        let position = acquired.position_for(self)?;
        Some((|| {
            if self.traversal.checkpoint_at(position.value()).is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if let Some(outcome) = self.visit_verified_scalar_position(
                position,
                super::buffered::SourceRepresentation::Buffered,
                visitor,
            ) {
                return Ok(outcome);
            }
            let ControlFlow::Continue(mut cursor) =
                SourceCursor::new(self.traversal, position.value())?
            else {
                return Ok(ControlFlow::Break(()));
            };
            cursor.consumed_depth = self.consumed_depth + 1;
            cursor.representation = super::buffered::SourceRepresentation::Buffered;
            Ok(cursor.visit_source_root(visitor))
        })())
    }

    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        if let Some(outcome) =
            self.visit_verified_scalar_position(position, self.representation, visitor)
        {
            return outcome;
        }
        let Ok(ControlFlow::Continue(mut cursor)) =
            SourceCursor::new(self.traversal, position.value())
        else {
            return ControlFlow::Break(());
        };
        cursor.consumed_depth = self.consumed_depth + 1;
        cursor.representation = self.representation;
        cursor.visit_source_root(visitor)
    }
}
