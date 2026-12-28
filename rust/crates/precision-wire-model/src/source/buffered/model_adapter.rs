use std::marker::PhantomData;
use std::ops::ControlFlow;

use super::{BufferedSource, BufferedSourceConstruction, BufferedSourceModel, SourceContract};
use crate::{
    BufferedAcquisitionError, BufferedModelError, BufferedSourceError, ModelProjectionError,
    ModelVisitor, Projection, SourceConstruction, SourceDefault, SourceModel, SourceNode,
    WireValue,
};

/// Static adapter requiring the model's explicit buffered conversion capability.
#[derive(Debug)]
pub struct Buffered<T>(PhantomData<fn() -> T>);

impl<T: BufferedSourceModel> SourceModel for Buffered<T> {
    type Error = BufferedModelError<T::Error>;

    fn classify_source_failure(source: &Self::Error) -> crate::SourceFailureClass {
        match source {
            BufferedModelError::Acquisition { .. } => crate::SourceFailureClass::Operational,
            BufferedModelError::Domain { source } => T::classify_buffered_failure(source),
        }
    }
    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        match source {
            BufferedModelError::Acquisition { source } => source.visit_diagnostics(visitor),
            BufferedModelError::Domain { source } => {
                T::visit_buffered_failure_diagnostics(source, visitor)
            }
        }
    }
    const SOURCE_CONTRACT: SourceContract = SourceContract::Buffered;

    fn missing_value() -> Option<&'static dyn WireValue> {
        T::missing_buffered_value()
    }

    fn with_source(
        _operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        Err(BufferedModelError::Acquisition {
            source: BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnacquiredNode,
            ),
        })
    }

    fn with_acquired_source(
        operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        // TODO: Admit child mapping construction and returned-result custody.
        operation
            .with_child(
                |source| ModelProjectionError::Domain {
                    source: BufferedModelError::Domain { source },
                },
                |child| T::with_buffered_source(child, source, visitor).map(ControlFlow::Continue),
            )
            .map(|outcome| match outcome {
                ControlFlow::Continue(projected) => projected,
                ControlFlow::Break(()) => Projection::Stopped,
            })
    }
}

impl<T: BufferedSourceModel + SourceDefault> SourceDefault for Buffered<T> {
    fn default_value() -> &'static dyn WireValue {
        T::default_value()
    }
}

impl<T: BufferedSourceConstruction> SourceConstruction for Buffered<T> {
    type Value = T::Value;

    fn construct_direct(
        _operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, Self::Error> {
        Err(BufferedModelError::Acquisition {
            source: BufferedSourceError::Acquisition(BufferedAcquisitionError::UnacquiredNode),
        })
    }

    fn construct_acquired(
        operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self::Value>, ModelProjectionError<Self::Error>> {
        // TODO: Admit child mapping construction and returned-value custody.
        operation.with_child(
            |source| ModelProjectionError::Domain {
                source: BufferedModelError::Domain { source },
            },
            |child| T::construct_buffered(child, source),
        )
    }

    fn construct_missing() -> Option<Self::Value> {
        T::construct_buffered_missing()
    }
}
