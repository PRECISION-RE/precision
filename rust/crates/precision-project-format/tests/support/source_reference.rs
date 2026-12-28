#![cfg(test)]
use precision_fixtures::model_projection::project_model_acquired_source;
use precision_wire_model::{
    Buffered, BufferedConsumption, BufferedModelError, BufferedSource, BufferedSourceModel,
    ModelProjectionError, ModelVisitor, Projection, SourceContract, SourceModel, SourceNode,
    reference_source,
};
use std::{marker::PhantomData, ops::ControlFlow};
#[derive(Debug)]
pub(super) struct Reference<T>(PhantomData<T>);

impl<T: BufferedSourceModel> SourceModel for Reference<T> {
    type Error = BufferedModelError<T::Error>;
    const SOURCE_CONTRACT: SourceContract = SourceContract::Buffered;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            BufferedModelError::Acquisition { source } => source.visit_diagnostics(visitor),
            BufferedModelError::Domain { source } => {
                T::visit_buffered_failure_diagnostics(source, visitor)
            }
        }
    }

    fn with_source(
        _operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        _: SourceNode<'_>,
        _: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        panic!("referenced operation requires acquisition");
    }

    fn with_acquired_source(
        operation: &::precision_wire_model::ModelOperation<
            '_,
            '_,
            '_,
            ::precision_wire_model::ModelProjectionError<Self::Error>,
        >,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        let mut failure = None;
        let projected = reference_source(source, &mut |reference| {
            assert_eq!(reference.consumption(), BufferedConsumption::Referenced);
            match project_model_acquired_source::<Buffered<T>>(
                operation.context(),
                reference,
                visitor,
            ) {
                Ok(outcome) => outcome.into(),
                Err(error) => {
                    failure = Some(error);
                    ControlFlow::Break(())
                }
            }
        })
        .map_err(|source| ModelProjectionError::Acquisition { source });
        match failure {
            Some(error) => Err(error),
            None => projected,
        }
    }
}
