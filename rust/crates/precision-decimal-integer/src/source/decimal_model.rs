use std::num::ParseIntError;
use std::ops::ControlFlow;
use std::str::FromStr;

use precision_wire_model::{
    ModelVisitor, Projection, SourceConstruction, SourceModel, SourceNode, SourceShape,
    SourceShapeError,
};

use super::DecimalSourceError;
use crate::DecimalText;

impl<T: itoa::Integer + std::fmt::Debug + FromStr<Err = ParseIntError>> SourceModel
    for DecimalText<T>
{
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
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        let outcome = visitor(&DecimalText::new(value));
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        Ok(outcome.into())
    }
}

impl<T: itoa::Integer + std::fmt::Debug + FromStr<Err = ParseIntError>> SourceConstruction
    for DecimalText<T>
{
    type Value = T;

    fn construct_direct(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), T>, DecimalSourceError> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let text = decimal_source_text(source)?;
        super::parse_decimal_text::parse_decimal_text_for_model(text, operation)
    }
}

fn decimal_source_text(
    source: SourceNode<'_>,
) -> Result<precision_wire_model::WireText<'_>, DecimalSourceError> {
    let SourceNode::Text(text) = source else {
        return Err(SourceShapeError::Mismatch {
            expected: SourceShape::Text,
            found: source.shape(),
        }
        .into());
    };
    Ok(text)
}
