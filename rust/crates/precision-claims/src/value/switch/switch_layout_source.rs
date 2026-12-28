//! Typed construction of a switch layout: its fields are constructed, then checked by the layout's own constructor.

use std::ops::ControlFlow;

use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelOperation, ModelVisitor,
    Projection, SourceConstruction, SourceModel, SourceNode,
};
use thiserror::Error;

use super::switch_layout_fields::SwitchLayoutFields;
use super::{SwitchLayout, SwitchLayoutError};

/// Source failure of a switch layout: its fields, or the layout rules over them.
#[derive(Debug, Error)]
pub enum SwitchLayoutSourceError {
    /// The fields are not a valid switch layout source.
    #[error("invalid switch layout source fields")]
    Fields(#[source] <SwitchLayoutFields as SourceModel>::Error),
    /// The fields violate the layout rules.
    #[error("switch layout is invalid")]
    Layout(#[from] SwitchLayoutError),
}

/// Constructs the layout: the fields are constructed, then the layout's own constructor checks them.
impl SourceConstruction for SwitchLayout {
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, SwitchLayoutSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, SwitchLayoutSourceError> {
        let ControlFlow::Continue(fields) = operation
            .with_child(SwitchLayoutSourceError::Fields, |child| {
                <SwitchLayoutFields as SourceConstruction>::construct_direct(child, source)
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        match SwitchLayout::builder()
            .storage(fields.storage)
            .entry_size(fields.entry_size)
            .encoding(fields.encoding)
            .build()
        {
            Ok(layout) => Ok(ControlFlow::Continue(layout)),
            Err(source) => operation
                .fail(source.into())
                .map(|_| ControlFlow::Break(())),
        }
    }
}

impl SourceModel for SwitchLayout {
    type Error = SwitchLayoutSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        match source {
            SwitchLayoutSourceError::Fields(source) => {
                SwitchLayoutFields::classify_source_failure(source)
            }
            SwitchLayoutSourceError::Layout(_) => {
                precision_wire_model::SourceFailureClass::SemanticRejection
            }
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            SwitchLayoutSourceError::Fields(source) => {
                SwitchLayoutFields::visit_source_failure_diagnostics(source, visitor)
            }
            SwitchLayoutSourceError::Layout(_) => Ok(ControlFlow::Continue(())),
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

impl BufferedSourceConstruction for SwitchLayout {
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, SwitchLayoutSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, SwitchLayoutSourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

impl BufferedSourceModel for SwitchLayout {
    type Error = SwitchLayoutSourceError;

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

    #[test]
    fn layout_rule_refusal_is_a_semantic_rejection() {
        let source = SwitchLayoutSourceError::Layout(SwitchLayoutError::ZeroEntrySize);
        assert_eq!(
            SwitchLayout::classify_source_failure(&source),
            precision_wire_model::SourceFailureClass::SemanticRejection
        );
        assert!(matches!(
            source,
            SwitchLayoutSourceError::Layout(SwitchLayoutError::ZeroEntrySize)
        ));
    }

    #[test]
    fn field_shape_failure_remains_intact_during_diagnostic_traversal() {
        use precision_wire_model::{ObjectModelError, SourceShape, SourceShapeError};

        let mut source =
            SwitchLayoutSourceError::Fields(ObjectModelError::Shape(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: SourceShape::Null,
            }));
        let mut visitor = |_| panic!("shape failure owns no diagnostic custody");
        assert!(
            SwitchLayout::visit_source_failure_diagnostics(&mut source, &mut visitor)
                .unwrap()
                .is_continue()
        );
        assert!(
            <SwitchLayout as BufferedSourceModel>::visit_buffered_failure_diagnostics(
                &mut source,
                &mut visitor
            )
            .unwrap()
            .is_continue()
        );
        assert!(matches!(
            source,
            SwitchLayoutSourceError::Fields(ObjectModelError::Shape(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: SourceShape::Null
            }))
        ));
    }
}
