use std::{error::Error, ops::ControlFlow};

use super::{ModelVisitor, SourceNode};
use crate::Projection;

/// Validation of a direct model whose bounded constructed output is discarded.
pub type DirectSourceValidation<Domain> = fn(
    &crate::ModelOperation<'_, '_, '_, Domain>,
    SourceNode<'_>,
) -> Result<ControlFlow<()>, Domain>;

/// Model-owned source validation and normalized immutable projection.
///
/// Implementations validate the complete model before invoking the consumer.
/// Callers use `project_model_source` for checked completion.
/// This trait does not establish resource admission for an arbitrary implementation.
/// A checked implementation transfers its failure before releasing its final local source grant.
pub trait SourceModel {
    /// Original structured schema or domain failure.
    type Error: Error + 'static;

    /// Inspects a failure without consuming its original diagnostic.
    ///
    /// This disposition does not certify persisted damage or resource admission.
    fn classify_source_failure(_: &Self::Error) -> super::SourceFailureClass {
        super::SourceFailureClass::Unknown
    }

    /// Visits each managed diagnostic owned by this model's original failure.
    ///
    /// The visitor receives exclusive custody and may stop the traversal.
    /// The enclosing operation selects the cause and governs prior stops.
    ///
    /// # Errors
    /// Original diagnostic ownership or visitor refusal.
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut super::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, super::SourceDiagnosticFinalizationError>;

    /// Representation required from the format entrance before typed conversion.
    const SOURCE_CONTRACT: super::SourceContract = super::SourceContract::Direct;

    /// A direct model that uses its acquired entrance for proved buffered descendants.
    const INHERITS_BUFFERED_OPERATION: bool = false;

    /// Exposes direct validation when projection only constructs and delivers a bounded value.
    ///
    /// The operation validates the same input and retains the originating account through
    /// destruction of that value. A staged, acquired or independently borrowed projection
    /// has no such shortcut.
    fn direct_validation() -> Option<DirectSourceValidation<Self::Error>> {
        None
    }

    /// Converts format-prepared representation through an explicit staged operation.
    ///
    /// # Errors
    /// Unsupported staged operation or original model failure.
    fn with_staged_source(
        _operation: &crate::ModelOperation<'_, '_, '_, super::ModelProjectionError<Self::Error>>,
        _: super::StagedSource<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, super::ModelProjectionError<Self::Error>> {
        Err(super::ModelProjectionError::Staging {
            source: super::SourceStagingError::UnsupportedModel {
                target: std::any::type_name::<Self>(),
            },
        })
    }

    /// Converts a typed acquired source through an explicit model capability.
    ///
    /// # Errors
    /// Unsupported acquired operation or original model failure.
    fn with_acquired_source(
        _operation: &crate::ModelOperation<'_, '_, '_, super::ModelProjectionError<Self::Error>>,
        _: super::BufferedSource<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, super::ModelProjectionError<Self::Error>> {
        Err(super::ModelProjectionError::Acquisition {
            source: super::BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnsupportedModel {
                    target: std::any::type_name::<Self>(),
                },
            ),
        })
    }

    /// Normalized value accepted for an implicitly missing declared field.
    ///
    /// None requires the field; a supplied value is replayed through the checked wire boundary.
    fn missing_value() -> Option<&'static dyn crate::WireValue> {
        None
    }

    /// Adds validation after this model accepts its source and before delivery.
    ///
    /// The caller admits the validation and visitor environments. Validation
    /// may stop the operation before the first consumer effect.
    ///
    /// # Errors
    /// The model's original source or delivery refusal.
    fn with_source_before_delivery(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        validate: Option<&mut dyn FnMut() -> ControlFlow<()>>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        match validate {
            Some(validate) => Self::with_source(operation, source, &mut |value| {
                if validate().is_break() {
                    return ControlFlow::Break(());
                }
                match operation.context().checkpoint() {
                    Ok(ControlFlow::Continue(())) => visitor(value),
                    Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                    Err(source) => {
                        crate::traversal::root_scope::record_fault(source);
                        ControlFlow::Break(())
                    }
                }
            }),
            None => Self::with_source(operation, source, visitor),
        }
    }

    /// Projects validated source; a bounded value may be constructed through `SourceConstruction`, and an
    /// unbounded value is never materialized.
    ///
    /// # Errors
    /// Original schema, conversion, normalization or producer-protocol refusal.
    fn with_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error>;
}
