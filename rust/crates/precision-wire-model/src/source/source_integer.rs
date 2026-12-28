use std::num::ParseIntError;
use std::ops::ControlFlow;
use std::str::FromStr;

use super::{
    ModelVisitor, ScalarSourceError, SourceConstruction, SourceModel, SourceNode, SourceShape,
    SourceShapeError,
};
use crate::Projection;

/// Converts a borrowed numeric spelling through its original integer parser.
///
/// # Errors
/// Wrong structural kind or original typed conversion refusal.
pub fn source_integer<T: FromStr<Err = ParseIntError>>(
    source: SourceNode<'_>,
) -> Result<T, ScalarSourceError> {
    let spelling = match source {
        SourceNode::Number(spelling) => spelling,
        SourceNode::NumberView(_) => {
            return Err(ScalarSourceError::CheckedNumberRequiresPrimitive {
                target: std::any::type_name::<T>(),
            });
        }
        _ => {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Number,
                found: source.shape(),
            }
            .into());
        }
    };
    spelling
        .parse()
        .map_err(|source| ScalarSourceError::Integer {
            target: std::any::type_name::<T>(),
            source,
        })
}

macro_rules! integer_source_model {
    ($integer:ty, $parse:ident $(, $inherited:ident)?) => {
        impl SourceModel for $integer {
            type Error = ScalarSourceError;

            fn classify_source_failure(source: &Self::Error) -> crate::SourceFailureClass {
                source.classify()
            }

            fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut crate::SourceDiagnosticVisitor<'_>) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
                source.visit_diagnostics(visitor)
            }

            fn with_source(_operation: &crate::ModelOperation<'_, '_, '_, Self::Error>, source: SourceNode<'_>, visitor: &mut ModelVisitor<'_>) -> Result<Projection, Self::Error> {
                let ControlFlow::Continue(value) = $parse::<Self>(source)? else { return Ok(Projection::Stopped); };
                let outcome = visitor(&value);
                if crate::projection_checkpoint()?.is_break() { return Ok(Projection::Stopped); }
                Ok(outcome.into())
            }

            $(
                const INHERITS_BUFFERED_OPERATION: bool = true;

                fn with_acquired_source(
                    _: &crate::ModelOperation<'_, '_, '_, crate::ModelProjectionError<Self::Error>>,
                    _: crate::BufferedSource<'_>,
                    _: &mut ModelVisitor<'_>,
                ) -> Result<Projection, crate::ModelProjectionError<Self::Error>> {
                    super::buffered::$inherited::<Self, ()>().map(Projection::from)
                        .map_err(|source| crate::ModelProjectionError::Domain { source: source.into() })
                }
            )?
        }

        impl SourceConstruction for $integer {
            type Value = Self;

            fn construct_direct(_operation: &crate::ModelOperation<'_, '_, '_, Self::Error>, source: SourceNode<'_>) -> Result<ControlFlow<(), Self>, Self::Error> {
                $parse::<Self>(source)
            }

            $(
                fn construct_acquired(
                    _: &crate::ModelOperation<'_, '_, '_, crate::ModelProjectionError<Self::Error>>,
                    _: crate::BufferedSource<'_>,
                ) -> Result<ControlFlow<(), Self>, crate::ModelProjectionError<Self::Error>> {
                    super::buffered::$inherited::<Self, Self>()
                        .map_err(|source| crate::ModelProjectionError::Domain { source: source.into() })
                }
            )?
        }
    };
}

fn ordinary_integer<T: FromStr<Err = ParseIntError> + super::checked_integer::CheckedInteger>(
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), T>, ScalarSourceError> {
    if crate::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if let SourceNode::NumberView(view) = source {
        return super::checked_integer::checked_integer(view, true);
    }
    if matches!(source, SourceNode::Number("-0")) {
        return Err(ScalarSourceError::NegativeZero {
            target: std::any::type_name::<T>(),
        });
    }
    source_integer(source).map(ControlFlow::Continue)
}

fn wide_integer<T: FromStr<Err = ParseIntError> + super::checked_integer::CheckedInteger>(
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), T>, ScalarSourceError> {
    if crate::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if let SourceNode::NumberView(view) = source {
        return super::checked_integer::checked_integer(view, false);
    }
    source_integer(source).map(ControlFlow::Continue)
}

integer_source_model!(u8, ordinary_integer);
integer_source_model!(u16, ordinary_integer);
integer_source_model!(u32, ordinary_integer);
integer_source_model!(u64, ordinary_integer);
integer_source_model!(i8, ordinary_integer);
integer_source_model!(i16, ordinary_integer);
integer_source_model!(i32, ordinary_integer);
integer_source_model!(i64, ordinary_integer);
integer_source_model!(u128, wide_integer, unsupported_integer);
integer_source_model!(i128, wide_integer, unsupported_integer);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prior_typed_stop_precedes_integer_kind_and_negative_zero() {
        let context = crate::SourceContext::refusing();
        let operation = crate::ModelOperation::raw(&context);
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                u8::construct_direct(&operation, SourceNode::Number("-0")),
                Ok(ControlFlow::Break(()))
            ));
            assert!(matches!(
                u128::construct_direct(&operation, SourceNode::Null),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
