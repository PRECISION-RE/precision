//! The source entrances of a canonical decimal quantity: one parser owns the spelling of every quantity.

use precision_decimal_integer::{DecimalSourceError, DecimalText};
use precision_wire_model::{SourceConstruction, SourceNode};
use std::ops::ControlFlow;

/// Constructs a quantity from its canonical unsigned decimal text.
///
/// # Errors
/// The decimal refusal, or a source that is not text.
pub(crate) fn construct_decimal_quantity<T>(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, DecimalSourceError>,
    source: SourceNode<'_>,
    wrap: fn(u64) -> T,
) -> Result<ControlFlow<(), T>, DecimalSourceError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // TODO: Admit the wrapper and returned value through the actual caller handoff.
    Ok(
        <DecimalText<u64> as SourceConstruction>::construct_direct(operation, source)?
            .map_continue(wrap),
    )
}

/// The construction and projection entrances of a decimal quantity over one unsigned integer.
///
/// Every path is fully qualified: the expansion resolves at the declaring module.
macro_rules! decimal_quantity_sources {
    ($quantity:ty, $wrap:expr) => {
        impl ::precision_wire_model::SourceConstruction for $quantity {
            type Value = Self;

            fn construct_direct(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_decimal_integer::DecimalSourceError>, source: ::precision_wire_model::SourceNode<'_>,
            ) -> Result<::std::ops::ControlFlow<(), Self>, ::precision_decimal_integer::DecimalSourceError> {
                crate::size::decimal_quantity_source::construct_decimal_quantity(operation, source, $wrap)
            }
        }

        impl ::precision_wire_model::SourceModel for $quantity {
            type Error = ::precision_decimal_integer::DecimalSourceError;

            fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { source.classify() }

            fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                source.visit_diagnostics(visitor)
            }

            fn with_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_decimal_integer::DecimalSourceError>, source: ::precision_wire_model::SourceNode<'_>,
                visitor: &mut ::precision_wire_model::ModelVisitor<'_>,
            ) -> Result<::precision_wire_model::Projection, Self::Error> {
                let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::SourceConstruction>::construct_direct(operation,
                    source,
                )? else { return Ok(::precision_wire_model::Projection::Stopped); };
                let outcome = visitor(&value);
                if ::precision_wire_model::projection_checkpoint()?.is_break() { return Ok(::precision_wire_model::Projection::Stopped); }
                Ok(outcome.into())
            }
        }

        impl ::precision_wire_model::BufferedSourceConstruction for $quantity {
            type Value = Self;

            fn construct_buffered(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_decimal_integer::DecimalSourceError>, source: ::precision_wire_model::BufferedSource<'_>,
            ) -> Result<::std::ops::ControlFlow<(), Self>, ::precision_decimal_integer::DecimalSourceError> {
                <Self as ::precision_wire_model::SourceConstruction>::construct_direct(operation, source.node())
            }
        }

        impl ::precision_wire_model::BufferedSourceModel for $quantity {
            type Error = ::precision_decimal_integer::DecimalSourceError;

            fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { source.classify() }

            fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                source.visit_diagnostics(visitor)
            }

            fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_decimal_integer::DecimalSourceError>, source: ::precision_wire_model::BufferedSource<'_>,
                visitor: &mut ::precision_wire_model::ModelVisitor<'_>,
            ) -> Result<::precision_wire_model::Projection, Self::Error> {
                let ::std::ops::ControlFlow::Continue(value) =
                    <Self as ::precision_wire_model::BufferedSourceConstruction>::construct_buffered(operation,
                        source,
                    )? else { return Ok(::precision_wire_model::Projection::Stopped); };
                let outcome = visitor(&value);
                if ::precision_wire_model::projection_checkpoint()?.is_break() { return Ok(::precision_wire_model::Projection::Stopped); }
                Ok(outcome.into())
            }
        }
    };
}
pub(crate) use decimal_quantity_sources;
