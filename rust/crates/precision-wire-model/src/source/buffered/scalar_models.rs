use super::{BufferedSourceConstruction, BufferedSourceModel};
use crate::{
    BufferedOperationError, BufferedSource, ModelVisitor, Projection, SourceConstruction,
    SourceModel,
};
use std::ops::ControlFlow;

macro_rules! buffered_scalars {
    ($($scalar:ty),+ $(,)?) => {
        $(impl BufferedSourceModel for $scalar {
            type Error = <Self as SourceModel>::Error;
            fn classify_buffered_failure(source: &Self::Error) -> crate::SourceFailureClass {
                <Self as SourceModel>::classify_source_failure(source)
            }
            fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut crate::SourceDiagnosticVisitor<'_>) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
                <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
            }
            fn with_buffered_source(operation: &crate::ModelOperation<'_, '_, '_, Self::Error>, source: BufferedSource<'_>, visitor: &mut ModelVisitor<'_>) -> Result<Projection, Self::Error> {
                <Self as SourceModel>::with_source(operation, source.node(), visitor)
            }
        })+
    };
}

buffered_scalars!(bool, String, u8, u16, u32, u64, i8, i16, i32, i64);

pub(in crate::source) fn unsupported_integer<Integer, Output>()
-> Result<ControlFlow<(), Output>, BufferedOperationError> {
    if crate::projection_checkpoint()
        .map_err(BufferedOperationError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Err(BufferedOperationError::UnsupportedInteger {
        target: std::any::type_name::<Integer>(),
    })
}

macro_rules! unsupported_buffered_integers {
    ($($integer:ty),+ $(,)?) => {
        $(impl BufferedSourceModel for $integer {
            type Error = BufferedOperationError;
            fn classify_buffered_failure(_: &Self::Error) -> crate::SourceFailureClass {
                crate::SourceFailureClass::Operational
            }
            fn visit_buffered_failure_diagnostics(_: &mut Self::Error, _: &mut crate::SourceDiagnosticVisitor<'_>) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
                Ok(ControlFlow::Continue(()))
            }
            fn with_buffered_source(_operation: &crate::ModelOperation<'_, '_, '_, Self::Error>, _: BufferedSource<'_>, _: &mut ModelVisitor<'_>) -> Result<Projection, Self::Error> {
                unsupported_integer::<Self, ()>().map(Projection::from)
            }
        })+
    };
}

unsupported_buffered_integers!(u128, i128);

macro_rules! buffered_constructed_integers {
    ($($integer:ty),+ $(,)?) => {
        $(impl BufferedSourceConstruction for $integer {
            type Value = Self;
            fn construct_buffered(operation: &crate::ModelOperation<'_, '_, '_, <Self as BufferedSourceModel>::Error>, source: BufferedSource<'_>) -> Result<ControlFlow<(), Self>, <Self as BufferedSourceModel>::Error> {
                <Self as SourceConstruction>::construct_direct(operation, source.node())
            }
        })+
    };
}

buffered_constructed_integers!(u8, u16, u32, u64, i8, i16, i32, i64);

impl BufferedSourceConstruction for bool {
    type Value = Self;
    fn construct_buffered(
        operation: &crate::ModelOperation<'_, '_, '_, <Self as BufferedSourceModel>::Error>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, <Self as BufferedSourceModel>::Error> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prior_typed_stop_precedes_unsupported_buffered_integer() {
        let context = crate::SourceContext::refusing();
        let operation = crate::ModelOperation::raw(&context);
        let source = BufferedSource::new(crate::SourceNode::Null);
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                i128::with_buffered_source(&operation, source, &mut |_| panic!("stopped visitor")),
                Ok(Projection::Stopped)
            ));
            assert!(matches!(
                u128::with_buffered_source(&operation, source, &mut |_| panic!("stopped visitor")),
                Ok(Projection::Stopped)
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert!(matches!(
            i128::with_buffered_source(&operation, source, &mut |_| panic!("unsupported visitor")),
            Err(BufferedOperationError::UnsupportedInteger { target: "i128" })
        ));
    }
}
