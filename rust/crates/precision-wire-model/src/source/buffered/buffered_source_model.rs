use std::error::Error;

use super::BufferedSource;
use crate::{ModelVisitor, Projection, WireValue};

/// Explicit model capability for a typed acquired buffered representation.
///
/// Implementations preserve buffered conversion recursively through every participating child.
/// This capability establishes no resource admission for arbitrary implementations.
/// A checked implementation transfers its failure before releasing its final local source grant.
pub trait BufferedSourceModel {
    /// Original buffered schema, conversion or domain refusal.
    type Error: Error + 'static;

    /// Inspects a buffered failure without consuming its original diagnostic.
    ///
    /// This disposition does not certify persisted damage or resource admission.
    fn classify_buffered_failure(_: &Self::Error) -> crate::SourceFailureClass {
        crate::SourceFailureClass::Unknown
    }

    /// Visits each managed diagnostic owned by this buffered model's original failure.
    ///
    /// The visitor receives exclusive custody and may stop the traversal.
    /// The enclosing operation selects the cause and governs prior stops.
    ///
    /// # Errors
    /// Original diagnostic ownership or visitor refusal.
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError>;

    /// Stable normalized value for an implicitly missing buffered field.
    fn missing_buffered_value() -> Option<&'static dyn WireValue> {
        None
    }

    /// Validates the complete acquired model before invoking its consumer.
    ///
    /// # Errors
    /// Original typed buffered conversion, domain or protocol refusal.
    fn with_buffered_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error>;
}
