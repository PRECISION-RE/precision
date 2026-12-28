use precision_decimal_integer::{DecimalSourceError, DecimalText};
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelOperation, ModelVisitor,
    Projection, SourceConstruction, SourceModel, SourceNode,
};
use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};
use std::ops::ControlFlow;

/// Signed byte displacement, serialized as canonical decimal text.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel,
)]
#[serde(transparent)]
#[wire(view = ByteDisplacementView)]
pub struct ByteDisplacement(#[serde(with = "precision_decimal_integer::decimal_string")] i64);

impl ByteDisplacement {
    /// Signed distance in bytes from a separately identified base.
    #[must_use]
    pub const fn new(bytes: i64) -> Self {
        Self(bytes)
    }

    /// Signed byte distance.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

impl SourceConstruction for ByteDisplacement {
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, DecimalSourceError>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, DecimalSourceError> {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // TODO: Admit the returned scalar and wrapper through the caller handoff.
        Ok(
            <DecimalText<i64> as SourceConstruction>::construct_direct(operation, source)?
                .map_continue(Self::new),
        )
    }
}

impl SourceModel for ByteDisplacement {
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

impl BufferedSourceConstruction for ByteDisplacement {
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, DecimalSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, DecimalSourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

impl BufferedSourceModel for ByteDisplacement {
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
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as BufferedSourceConstruction>::construct_buffered(operation, source)?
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_distances_preserve_boundaries_and_have_one_zero_encoding() {
        for value in [i64::MIN, -1, 0, 1, i64::MAX] {
            let distance = ByteDisplacement::new(value);
            assert_eq!(distance.get(), value);
            let text = serde_json::to_string(&distance).unwrap();
            assert_eq!(text, format!("\"{value}\""));
            assert_eq!(
                serde_json::from_str::<ByteDisplacement>(&text).unwrap(),
                distance
            );
        }
        for invalid in [
            "0",
            "\"-0\"",
            "\"+1\"",
            "\"-01\"",
            "\"9223372036854775808\"",
            "\"-9223372036854775809\"",
        ] {
            assert!(serde_json::from_str::<ByteDisplacement>(invalid).is_err());
        }
    }
}
