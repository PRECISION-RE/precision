use std::ops::ControlFlow;

use precision_decimal_integer::{DecimalSourceError, DecimalText};
use precision_wire_model::{CharacterVisitor, WireCharacters, WireNode, WireText, WireValue};
use precision_wire_model::{
    ModelOperation, ModelVisitor, Projection, SourceConstruction, SourceModel, SourceNode,
};

use super::VirtualAddress;

impl WireValue for VirtualAddress {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        visitor(WireNode::Text(WireText::Characters(self)))
    }
}

impl WireCharacters for VirtualAddress {
    fn utf8_len(&self) -> usize {
        DecimalText::new(self.get()).utf8_len()
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        DecimalText::new(self.get()).visit_characters(visitor)
    }
}

impl SourceModel for VirtualAddress {
    type Error = DecimalSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, DecimalSourceError>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        let outcome = visitor(&value);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        Ok(outcome.into())
    }
}

impl SourceConstruction for VirtualAddress {
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, DecimalSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // TODO: Admit the returned scalar and wrapper through the caller handoff.
        Ok(
            <DecimalText<u64> as SourceConstruction>::construct_direct(operation, source)?
                .map_continue(VirtualAddress::new),
        )
    }
}

impl precision_wire_model::BufferedSourceModel for VirtualAddress {
    type Error = DecimalSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_buffered_source(
        operation: &ModelOperation<'_, '_, '_, DecimalSourceError>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

impl precision_wire_model::BufferedSourceConstruction for VirtualAddress {
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, DecimalSourceError>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, DecimalSourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}
