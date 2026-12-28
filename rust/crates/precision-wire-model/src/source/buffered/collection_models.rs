use super::{Buffered, BufferedSource, BufferedSourceModel};
use crate::{
    ModelProjectionError, ModelVisitor, Projection, SequenceModelError, SourceModel, WireValue,
};

impl<T: BufferedSourceModel> BufferedSourceModel for Option<T> {
    type Error = ModelProjectionError<T::Error>;

    fn classify_buffered_failure(source: &Self::Error) -> crate::SourceFailureClass {
        source.classify(T::classify_buffered_failure)
    }
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(T::visit_buffered_failure_diagnostics, visitor)
    }
    fn missing_buffered_value() -> Option<&'static dyn WireValue> {
        Some(&None::<u8>)
    }
    fn with_buffered_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        if matches!(source.node(), crate::SourceNode::Null) {
            return Ok(super::super::option_source::visit_absent_option(visitor)?);
        }
        match super::super::present_option::project_buffered_option::<T>(
            operation.context(),
            source,
            visitor,
        ) {
            Err(source) => operation.fail(source).map(|_| Projection::Stopped),
            outcome => outcome,
        }
    }
}

impl<T: BufferedSourceModel> BufferedSourceModel for Vec<T> {
    type Error = SequenceModelError<crate::BufferedModelError<T::Error>>;

    fn classify_buffered_failure(source: &Self::Error) -> crate::SourceFailureClass {
        <Vec<Buffered<T>> as SourceModel>::classify_source_failure(source)
    }
    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        <Vec<Buffered<T>> as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }
    fn with_buffered_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Vec<Buffered<T>> as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CollectionSourceError, SourceFailureClass};

    struct SemanticOnly;
    struct UnknownOnly;
    struct ReentrantOnly;

    impl BufferedSourceModel for SemanticOnly {
        type Error = std::io::Error;
        fn visit_buffered_failure_diagnostics(
            _: &mut Self::Error,
            _: &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
            Ok(std::ops::ControlFlow::Continue(()))
        }

        fn classify_buffered_failure(_: &Self::Error) -> SourceFailureClass {
            SourceFailureClass::SemanticRejection
        }

        fn with_buffered_source(
            _: &crate::ModelOperation<'_, '_, '_, Self::Error>,
            _: BufferedSource<'_>,
            _: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            panic!("classification does not project")
        }
    }

    impl BufferedSourceModel for UnknownOnly {
        type Error = std::io::Error;
        fn visit_buffered_failure_diagnostics(
            _: &mut Self::Error,
            _: &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
            Ok(std::ops::ControlFlow::Continue(()))
        }

        fn with_buffered_source(
            _: &crate::ModelOperation<'_, '_, '_, Self::Error>,
            _: BufferedSource<'_>,
            _: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            panic!("classification does not project")
        }
    }

    impl BufferedSourceModel for ReentrantOnly {
        type Error = std::io::Error;
        fn visit_buffered_failure_diagnostics(
            _: &mut Self::Error,
            _: &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<std::ops::ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
            Ok(std::ops::ControlFlow::Continue(()))
        }

        fn classify_buffered_failure(_: &Self::Error) -> SourceFailureClass {
            assert!(matches!(
                crate::projection_checkpoint(),
                Ok(std::ops::ControlFlow::Break(()))
            ));
            SourceFailureClass::SemanticRejection
        }

        fn with_buffered_source(
            _: &crate::ModelOperation<'_, '_, '_, Self::Error>,
            _: BufferedSource<'_>,
            _: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            panic!("classification does not project")
        }
    }

    #[test]
    fn buffered_only_models_preserve_identity_through_optional_and_indexed_wrappers() {
        let semantic = ModelProjectionError::Domain {
            source: std::io::Error::from(std::io::ErrorKind::InvalidData),
        };
        assert_eq!(
            <Option<SemanticOnly> as BufferedSourceModel>::classify_buffered_failure(&semantic),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            <Option<UnknownOnly> as BufferedSourceModel>::classify_buffered_failure(&semantic),
            SourceFailureClass::Unknown
        );
        let indexed = SequenceModelError::Elements(CollectionSourceError::Element {
            index: 3,
            source: ModelProjectionError::Domain {
                source: crate::BufferedModelError::Domain {
                    source: std::io::Error::from(std::io::ErrorKind::InvalidData),
                },
            },
        });
        assert_eq!(
            <Vec<SemanticOnly> as BufferedSourceModel>::classify_buffered_failure(&indexed),
            SourceFailureClass::SemanticRejection
        );
        assert!(matches!(
            indexed,
            SequenceModelError::Elements(CollectionSourceError::Element { index: 3, .. })
        ));
    }

    #[test]
    fn inspection_reentry_observes_the_selected_original_stop() {
        let outcome = crate::with_typed_failure_scope(|capture| {
            let retained = std::cell::RefCell::new(None);
            capture.retain_failure(
                &retained,
                || {
                    let cause = ModelProjectionError::Domain {
                        source: std::io::Error::from(std::io::ErrorKind::InvalidData),
                    };
                    assert_eq!(
                        <Option<ReentrantOnly> as BufferedSourceModel>::classify_buffered_failure(
                            &cause
                        ),
                        SourceFailureClass::SemanticRejection
                    );
                    std::io::Error::other("original")
                },
                |_| std::io::Error::other("protocol"),
            );
            Err::<(), _>(retained.into_inner().unwrap())
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.to_string() == "original")
        );
    }
}
