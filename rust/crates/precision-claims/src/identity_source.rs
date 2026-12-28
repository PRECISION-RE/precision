//! Canonical identity spelling of the identifiers that wrap one input identity.

use precision_binary_model::{InputIdentity, InputIdentitySourceError};
use precision_wire_model::{ModelVisitor, Projection, SourceNode, WireValue};
use std::ops::ControlFlow;

/// Validates identity spelling text and constructs the identifier that wraps its identity.
///
/// # Errors
/// The identity spelling refusal, or a source that is not text.
pub(crate) fn construct_identity<T>(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, InputIdentitySourceError>,
    source: SourceNode<'_>,
    wrap: impl FnOnce(InputIdentity) -> T,
) -> Result<ControlFlow<(), T>, InputIdentitySourceError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // TODO: Admit the wrapper and returned identity handoff under the original account.
    Ok(
        <InputIdentity as precision_wire_model::SourceConstruction>::construct_direct(
            operation, source,
        )?
        .map_continue(wrap),
    )
}

/// Validates identity spelling text and projects the identifier that wraps its identity.
///
/// # Errors
/// The identity spelling refusal, or a source that is not text.
pub(crate) fn project_identity<T: WireValue>(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, InputIdentitySourceError>,
    source: SourceNode<'_>,
    visitor: &mut ModelVisitor<'_>,
    wrap: impl FnOnce(InputIdentity) -> T,
) -> Result<Projection, InputIdentitySourceError> {
    let ControlFlow::Continue(value) = construct_identity(operation, source, wrap)? else {
        return Ok(Projection::Stopped);
    };
    let outcome = visitor(&value);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    Ok(outcome.into())
}

/// The construction and buffered entrances of an identifier that wraps one input identity.
macro_rules! identity_constructions {
    ($identifier:ty, $wrap:expr) => {
        impl ::precision_wire_model::SourceConstruction for $identifier {
            type Value = Self;

            fn construct_direct(
                operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_binary_model::InputIdentitySourceError>,
                source: ::precision_wire_model::SourceNode<'_>,
            ) -> Result<::std::ops::ControlFlow<(), Self>, ::precision_binary_model::InputIdentitySourceError> {
                crate::identity_source::construct_identity(operation, source, $wrap)
            }
        }

        impl ::precision_wire_model::BufferedSourceConstruction for $identifier {
            type Value = Self;

            fn construct_buffered(
                operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_binary_model::InputIdentitySourceError>,
                source: ::precision_wire_model::BufferedSource<'_>,
            ) -> Result<::std::ops::ControlFlow<(), Self>, ::precision_binary_model::InputIdentitySourceError> {
                <Self as ::precision_wire_model::SourceConstruction>::construct_direct(
                    operation,
                    source.node(),
                )
            }
        }

        impl ::precision_wire_model::BufferedSourceModel for $identifier {
            type Error = ::precision_binary_model::InputIdentitySourceError;

            fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                <::precision_binary_model::InputIdentity as ::precision_wire_model::SourceModel>::classify_source_failure(source)
            }

            fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                <::precision_binary_model::InputIdentity as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor)
            }

            fn with_buffered_source(
                operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_binary_model::InputIdentitySourceError>,
                source: ::precision_wire_model::BufferedSource<'_>,
                visitor: &mut ::precision_wire_model::ModelVisitor<'_>,
            ) -> Result<::precision_wire_model::Projection, Self::Error> {
                crate::identity_source::project_identity(operation, source.node(), visitor, $wrap)
            }
        }
    };
}
pub(crate) use identity_constructions;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prior_typed_stop_precedes_identity_shape() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let context = precision_wire_model::SourceContext::refusing();
            assert!(matches!(
                construct_identity(
                    &precision_wire_model::ModelOperation::raw(&context),
                    SourceNode::Null,
                    |identity| identity
                ),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
