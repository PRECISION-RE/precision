use super::{ModelProjectionError, ModelVisitor, SourceModel, SourceNode};
use crate::Projection;
use std::ops::ControlFlow;

impl<T: SourceModel> SourceModel for Option<T> {
    type Error = ModelProjectionError<T::Error>;

    fn classify_source_failure(source: &Self::Error) -> crate::SourceFailureClass {
        source.classify(T::classify_source_failure)
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(T::visit_source_failure_diagnostics, visitor)
    }

    const SOURCE_CONTRACT: super::SourceContract = T::SOURCE_CONTRACT;
    const INHERITS_BUFFERED_OPERATION: bool = T::INHERITS_BUFFERED_OPERATION;

    fn with_staged_source(
        operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: super::StagedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        if crate::model_projection_checkpoint::<Self::Error>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        if matches!(source.node(), SourceNode::Null) {
            return Ok(visit_absent_option(visitor)?);
        }
        project_nested_option::<T>(operation, super::ModelEntrance::Staged(source), visitor)
    }

    fn with_acquired_source(
        operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        source: super::BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, ModelProjectionError<Self::Error>> {
        if crate::model_projection_checkpoint::<Self::Error>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        if matches!(source.node(), SourceNode::Null) {
            return Ok(visit_absent_option(visitor)?);
        }
        project_nested_option::<T>(operation, super::ModelEntrance::Acquired(source), visitor)
    }

    fn missing_value() -> Option<&'static dyn crate::WireValue> {
        Some(&None::<u8>)
    }

    fn with_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        if matches!(source, SourceNode::Null) {
            return Ok(visit_absent_option(visitor)?);
        }
        match super::present_option::project_option::<T>(
            operation.context(),
            super::ModelEntrance::Direct(source),
            visitor,
        ) {
            Err(source) => operation.fail(source).map(|_| Projection::Stopped),
            outcome => outcome,
        }
    }
}

fn project_nested_option<T: SourceModel>(
    operation: &crate::ModelOperation<
        '_,
        '_,
        '_,
        ModelProjectionError<ModelProjectionError<T::Error>>,
    >,
    entrance: super::ModelEntrance<'_, '_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<ModelProjectionError<T::Error>>> {
    // TODO: Admit mapper construction and returned outcome under the original context.
    operation
        .with_child(
            |source: ModelProjectionError<T::Error>| {
                source.map_domain(|source| ModelProjectionError::Domain { source })
            },
            |_| {
                super::present_option::project_option::<T>(operation.context(), entrance, visitor)
                    .map(ControlFlow::Continue)
            },
        )
        .map(|outcome| match outcome {
            ControlFlow::Continue(projected) => projected,
            ControlFlow::Break(()) => Projection::Stopped,
        })
}

pub(super) fn visit_absent_option(
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, crate::ProjectionError> {
    let outcome = visitor(&None::<u8>);
    if crate::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    Ok(outcome.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ops::ControlFlow;

    #[test]
    fn present_option_preserves_original_account_and_local_stop() {
        use crate::source::test_support::LimitedScratchAccount;

        for limit in [1, u64::MAX] {
            let account = LimitedScratchAccount::new(limit);
            let context = crate::SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let mut visits = 0;
            let outcome = <Option<u8> as SourceModel>::with_source(
                &crate::ModelOperation::raw(&context),
                SourceNode::Number("7"),
                &mut |_| {
                    visits += 1;
                    ControlFlow::Break(())
                },
            );
            if limit == u64::MAX {
                assert!(matches!(outcome, Ok(Projection::Stopped)));
                assert_eq!(visits, 1);
            } else {
                assert!(matches!(outcome, Err(ModelProjectionError::Scratch(_))));
                assert_eq!(visits, 0);
            }
            assert_eq!(account.retained(), 1);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn prior_typed_stop_precedes_null_projection_and_construction() {
        let context = crate::SourceContext::refusing();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                <Option<u8> as SourceModel>::with_source(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Null,
                    &mut |_| panic!("stopped visitor")
                ),
                Ok(Projection::Stopped)
            ));
            assert!(matches!(
                <Option<u8> as crate::SourceConstruction>::construct_direct(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Null
                ),
                Ok(ControlFlow::Break(()))
            ));
            let staged = super::super::StagedSource::new(SourceNode::Null);
            let buffered = super::super::BufferedSource::new(SourceNode::Null);
            assert!(matches!(
                <Option<u8> as SourceModel>::with_staged_source(
                    &crate::ModelOperation::raw(&context),
                    staged,
                    &mut |_| panic!("stopped staged visitor")
                ),
                Ok(Projection::Stopped)
            ));
            assert!(matches!(
                <Option<u8> as SourceModel>::with_acquired_source(
                    &crate::ModelOperation::raw(&context),
                    buffered,
                    &mut |_| panic!("stopped acquired visitor")
                ),
                Ok(Projection::Stopped)
            ));
            assert!(matches!(
                <Option<u8> as super::super::BufferedSourceModel>::with_buffered_source(
                    &crate::ModelOperation::raw(&context),
                    buffered,
                    &mut |_| panic!("stopped buffered visitor")
                ),
                Ok(Projection::Stopped)
            ));
            assert!(matches!(
                <Option<u8> as crate::SourceConstruction>::construct_staged(
                    &crate::ModelOperation::raw(&context),
                    staged
                ),
                Ok(ControlFlow::Break(()))
            ));
            assert!(matches!(
                <Option<u8> as crate::SourceConstruction>::construct_acquired(
                    &crate::ModelOperation::raw(&context),
                    buffered
                ),
                Ok(ControlFlow::Break(()))
            ));
            assert!(matches!(
                <Option<u8> as super::super::BufferedSourceConstruction>::construct_buffered(
                    &crate::ModelOperation::raw(&context),
                    buffered
                ),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        let mut deliveries = 0;
        assert!(matches!(
            <Option<u8> as SourceModel>::with_source(
                &crate::ModelOperation::raw(&context),
                SourceNode::Null,
                &mut |_| {
                    deliveries += 1;
                    ControlFlow::Continue(())
                }
            ),
            Ok(Projection::Completed)
        ));
        assert_eq!(deliveries, 1);
    }

    #[test]
    fn null_visitor_cannot_hide_its_typed_stop_as_completion() {
        let context = crate::SourceContext::refusing();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert!(matches!(
                <Option<u8> as SourceModel>::with_source(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Null,
                    &mut |_| {
                        assert_eq!(capture.capture(), Ok(true));
                        ControlFlow::Continue(())
                    }
                ),
                Ok(Projection::Stopped)
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
