use std::cell::RefCell;
use std::ops::ControlFlow;

use super::{ModelProjectionError, SourceContext, SourceModel, SourceValue, project_model_value};
use crate::{
    NodeVisitor, Projection, ProjectionError, RepresentedMemberVisitor, TypedFailureCapture,
    WireText, visit_child_in,
};

/// Delivers a represented name with its scoped model provider under the enclosing failure owner.
#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
pub fn visit_represented_model_member<T, S, E>(
    context: &SourceContext<'_>,
    source: &S,
    name: WireText<'_>,
    capture: &TypedFailureCapture,
    failure: &RefCell<Option<E>>,
    model_error: impl Fn(ModelProjectionError<T::Error>) -> E,
    projection_error: impl Fn(ProjectionError) -> E,
    visitor: &mut RepresentedMemberVisitor<'_>,
) -> ControlFlow<()>
where
    T: SourceModel,
    S: SourceValue + ?Sized,
{
    // TODO: Admit the model provider callback and returned outcome before their construction.
    let project = |root: &mut NodeVisitor<'_>| {
        let mut deliver = |value: &dyn crate::WireValue| visit_child_in(context, value, root);
        let report = |construct: &mut dyn FnMut() -> ModelProjectionError<T::Error>| {
            capture.retain_failure(failure, || model_error(construct()), &projection_error);
        };
        let adapter_bytes = size_of_val(&deliver) + size_of_val(&report);
        if let Some(projected) = super::model_visit::try_project_reported_direct_value::<T, S>(
            context,
            source,
            &mut deliver,
            &report,
            adapter_bytes,
        ) {
            return projected.into();
        }
        match project_model_value::<T, S>(context, source, &mut deliver) {
            Ok(Projection::Completed) => ControlFlow::Continue(()),
            Ok(Projection::Stopped) => ControlFlow::Break(()),
            Err(source) => {
                capture.retain_failure(failure, || model_error(source), &projection_error);
                ControlFlow::Break(())
            }
        }
    };
    super::represented_value::visit_represented_value(
        context,
        name,
        capture,
        failure,
        &projection_error,
        |source| projection_error(source.into()),
        project,
        visitor,
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{
        ReleaseToken, ScratchAccount, ScratchRefusal, SourceNode, SourceScratchReceipt,
        SourceVisitor, project, with_typed_failure_scope,
    };

    #[derive(Debug)]
    struct LocalAccount {
        memory: LimitedScratchAccount,
        depth: Cell<usize>,
    }

    impl ScratchAccount for LocalAccount {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(ControlFlow::Continue(()))
        }

        fn reserve(&self, count: u64, bytes: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.memory.reserve(count, bytes)
        }

        fn release(&self, token: ReleaseToken, count: u64, bytes: u64) {
            self.memory.release(token, count, bytes);
        }

        fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
            self.memory.admit_entries(count)
        }

        fn with_local_scratch(
            &self,
            bytes: u64,
            resume: &mut dyn FnMut(),
        ) -> Result<(), ScratchRefusal> {
            let previous = self.depth.get();
            self.depth.set(previous + 1);
            let result = self.memory.with_local_scratch(bytes, resume);
            self.depth.set(previous);
            result
        }
    }

    #[derive(Debug)]
    struct Source<'a>(&'a std::cell::Cell<usize>);
    impl SourceValue for Source<'_> {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            self.0.set(self.0.get() + 1);
            visitor(SourceNode::Boolean(true))
        }
    }

    #[test]
    fn member_provider_projects_only_when_selected_and_releases_its_grant() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let projections = std::cell::Cell::new(0);
        let source = Source(&projections);
        let result = with_typed_failure_scope(|capture| {
            let failure = RefCell::<Option<std::io::Error>>::new(None);
            let flow = visit_represented_model_member::<bool, _, _>(
                &context,
                &source,
                WireText::Utf8("value"),
                capture,
                &failure,
                |_| std::io::Error::from(std::io::ErrorKind::InvalidData),
                |_| std::io::Error::from(std::io::ErrorKind::InvalidData),
                &mut |_, _| ControlFlow::Continue(()),
            );
            assert!(flow.is_continue());
            assert_eq!(projections.get(), 0);
            let flow = visit_represented_model_member::<bool, _, _>(
                &context,
                &source,
                WireText::Utf8("value"),
                capture,
                &failure,
                |_| std::io::Error::from(std::io::ErrorKind::InvalidData),
                |_| std::io::Error::from(std::io::ErrorKind::InvalidData),
                &mut |_, value| {
                    assert_eq!(
                        project(value, &mut |_| ControlFlow::Continue(())).unwrap(),
                        Projection::Completed
                    );
                    ControlFlow::Continue(())
                },
            );
            assert!(flow.is_continue());
            assert!(failure.into_inner().is_none());
            Ok::<_, std::io::Error>(())
        });
        assert!(result.is_ok());
        assert_eq!(projections.get(), 1);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn selected_model_failure_survives_nested_root_completion() {
        #[derive(Debug)]
        struct InvalidSource;
        impl SourceValue for InvalidSource {
            fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                visitor(SourceNode::Number("1"))
            }
        }
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let result = with_typed_failure_scope(|capture| {
            let failure = RefCell::<Option<std::io::Error>>::new(None);
            let flow = visit_represented_model_member::<bool, _, _>(
                &context,
                &InvalidSource,
                WireText::Utf8("value"),
                capture,
                &failure,
                |_| std::io::Error::from(std::io::ErrorKind::InvalidData),
                |_| std::io::Error::from(std::io::ErrorKind::Other),
                &mut |_, value| {
                    let projected = project(value, &mut |_| ControlFlow::Continue(()));
                    assert!(matches!(projected, Ok(Projection::Stopped)));
                    ControlFlow::Break(())
                },
            );
            assert!(flow.is_break());
            Err::<(), _>(failure.into_inner().expect("original model failure"))
        });
        assert!(
            matches!(result, Err(crate::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::InvalidData)
        );
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn direct_member_failure_reaches_the_outer_owner_while_locally_admitted() {
        #[derive(Debug)]
        struct InvalidSource;
        impl SourceValue for InvalidSource {
            fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                visitor(SourceNode::Number("1"))
            }
        }

        let account = LocalAccount {
            memory: LimitedScratchAccount::new(u64::MAX),
            depth: Cell::new(0),
        };
        let context = SourceContext::charged(&account);
        let outer_depth = Cell::new(usize::MAX);
        let selected = Cell::new(0);
        let result = with_typed_failure_scope(|capture| {
            let failure = RefCell::<Option<std::io::Error>>::new(None);
            let flow = visit_represented_model_member::<bool, _, _>(
                &context,
                &InvalidSource,
                WireText::Utf8("value"),
                capture,
                &failure,
                |_| {
                    assert!(account.depth.get() > outer_depth.get());
                    selected.set(selected.get() + 1);
                    std::io::Error::from(std::io::ErrorKind::InvalidData)
                },
                |_| std::io::Error::from(std::io::ErrorKind::Other),
                &mut |_, value| {
                    outer_depth.set(account.depth.get());
                    let result =
                        project(value, &mut |_| panic!("the invalid boolean was delivered"));
                    assert!(matches!(result, Ok(Projection::Stopped)));
                    ControlFlow::Break(())
                },
            );
            assert!(flow.is_break());
            Err::<(), _>(failure.into_inner().expect("original member failure"))
        });
        assert!(
            matches!(result, Err(crate::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::InvalidData)
        );
        assert_eq!(selected.get(), 1);
        assert_eq!(account.depth.get(), 0);
        assert_eq!(account.memory.retained(), 0);
    }

    #[test]
    fn a_raw_member_visit_retains_its_structured_missing_root_failure() {
        #[derive(Debug)]
        struct EmptySource;
        impl SourceValue for EmptySource {
            fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                ControlFlow::Continue(())
            }
        }

        let account = LocalAccount {
            memory: LimitedScratchAccount::new(u64::MAX),
            depth: Cell::new(0),
        };
        let context = SourceContext::charged(&account);
        let result = with_typed_failure_scope(|capture| {
            let failure =
                RefCell::<Option<(bool, ModelProjectionError<crate::ScalarSourceError>)>>::new(
                    None,
                );
            let flow = visit_represented_model_member::<bool, _, _>(
                &context,
                &EmptySource,
                WireText::Utf8("value"),
                capture,
                &failure,
                |source| (true, source),
                |source| (false, source.into()),
                &mut |_, value| {
                    assert!(!crate::traversal::root_scope::RootScope::is_active());
                    crate::traversal::root_scope::with_occurrence(7, || {
                        value.visit_root(&mut |_| panic!("an empty source delivered a value"))
                    })
                },
            );
            assert!(flow.is_break());
            let (mapped_model, source) = failure.into_inner().expect("missing root error");
            assert!(mapped_model);
            Err::<(), _>(source)
        });
        assert!(matches!(
            result,
            Err(crate::TypedFailureBoundaryError::Operation(
                ModelProjectionError::Occurrence {
                    index: 7,
                    source: ProjectionError::ZeroRoot
                }
            ))
        ));
        assert_eq!(account.depth.get(), 0);
        assert_eq!(account.memory.retained(), 0);
    }

    #[test]
    fn earlier_typed_stop_prevents_member_admission_and_callback() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let projections = std::cell::Cell::new(0);
        let result = with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let failure = RefCell::<Option<std::io::Error>>::new(None);
            let flow = visit_represented_model_member::<bool, _, _>(
                &context,
                &Source(&projections),
                WireText::Utf8("value"),
                capture,
                &failure,
                |_| std::io::Error::from(std::io::ErrorKind::InvalidData),
                |_| std::io::Error::from(std::io::ErrorKind::Other),
                &mut |_, _| panic!("member callback after stop"),
            );
            assert!(flow.is_break());
            assert!(failure.into_inner().is_none());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(crate::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(projections.get(), 0);
        assert_eq!(account.retained(), 0);
    }
}
