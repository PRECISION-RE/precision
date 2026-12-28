use std::ops::ControlFlow;

use super::{
    ModelVisitor, ScalarSourceError, SourceModel, SourceNode, SourceShape, SourceShapeError,
};
use crate::{NodeVisitor, Projection, WireNode, WireText, WireValue};

#[derive(Debug)]
struct StringSource<'source>(WireText<'source>);

impl WireValue for StringSource<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Text(self.0))
    }
}

impl SourceModel for String {
    type Error = ScalarSourceError;

    fn classify_source_failure(source: &Self::Error) -> crate::SourceFailureClass {
        source.classify()
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut crate::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
        source.visit_diagnostics(visitor)
    }

    fn with_source(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if crate::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let SourceNode::Text(text) = source else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: source.shape(),
            }
            .into());
        };
        let view = operation.context().reserve(
            1,
            (size_of::<StringSource<'_>>() + size_of::<crate::ScratchGrant<'_>>()) as u64,
        );
        match crate::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => return selected_projection_failure(operation, source.into()),
        }
        let _view = view?;
        let outcome = visitor(&StringSource(text));
        match crate::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => return selected_projection_failure(operation, source.into()),
        }
        Ok(outcome.into())
    }
}

fn selected_projection_failure(
    operation: &crate::ModelOperation<'_, '_, '_, ScalarSourceError>,
    source: ScalarSourceError,
) -> Result<Projection, ScalarSourceError> {
    operation.fail(source).map(|outcome| match outcome {
        ControlFlow::Continue(()) => Projection::Completed,
        ControlFlow::Break(()) => Projection::Stopped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;

    #[test]
    fn text_view_admission_preserves_siblings_and_refuses_before_delivery() {
        for limit in [1, u64::MAX] {
            let account = LimitedScratchAccount::new(limit);
            let context = crate::SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let mut delivered = false;
            let result = String::with_source(
                &crate::ModelOperation::raw(&context),
                SourceNode::Text(WireText::Utf8("a")),
                &mut |_| {
                    delivered = true;
                    ControlFlow::Continue(())
                },
            );
            if limit == 1 {
                assert!(matches!(result, Err(ScalarSourceError::Scratch(_))));
                assert!(!delivered);
            } else {
                assert!(matches!(result, Ok(Projection::Completed)));
                assert!(delivered);
            }
            assert_eq!(account.retained(), 1);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn prior_typed_stop_precedes_text_shape_validation() {
        let context = crate::SourceContext::refusing();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                String::with_source(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Null,
                    &mut |_| panic!("stopped visitor")
                ),
                Ok(Projection::Stopped)
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn text_visitor_cannot_hide_its_typed_stop_as_completion() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let outcome = crate::with_typed_failure_scope(|capture| {
            assert!(matches!(
                String::with_source(
                    &crate::ModelOperation::raw(&context),
                    SourceNode::Text(WireText::Utf8("a")),
                    &mut |_| {
                        assert_eq!(capture.capture(), Ok(true));
                        ControlFlow::Continue(())
                    }
                ),
                Ok(Projection::Stopped)
            ));
            assert_eq!(account.retained(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn typed_stop_during_text_view_admission_precedes_the_visitor() {
        #[derive(Debug)]
        struct StoppingAccount<'a> {
            capture: &'a crate::TypedFailureCapture,
            releases: std::cell::Cell<usize>,
            refused: bool,
        }
        impl crate::ScratchAccount for StoppingAccount<'_> {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, crate::ScratchRefusal> {
                assert_eq!(self.capture.capture(), Ok(true));
                if self.refused {
                    Err(crate::ScratchRefusal)
                } else {
                    Ok(crate::SourceScratchReceipt::raw())
                }
            }
            fn release(&self, _: crate::ReleaseToken, _: u64, _: u64) {
                self.releases.set(self.releases.get() + 1);
            }
            fn admit_entries(&self, _: u64) -> Result<(), crate::ScratchRefusal> {
                Ok(())
            }
        }
        for refused in [false, true] {
            let outcome = crate::with_typed_failure_scope(|capture| {
                let account = StoppingAccount {
                    capture,
                    releases: std::cell::Cell::new(0),
                    refused,
                };
                let context = crate::SourceContext::charged(&account);
                assert!(matches!(
                    String::with_source(
                        &crate::ModelOperation::raw(&context),
                        SourceNode::Text(WireText::Utf8("a")),
                        &mut |_| panic!("stopped visitor")
                    ),
                    Ok(Projection::Stopped)
                ));
                assert_eq!(account.releases.get(), usize::from(!refused));
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(crate::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }
}
