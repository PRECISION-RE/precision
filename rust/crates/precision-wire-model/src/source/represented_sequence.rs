use std::cell::RefCell;
use std::ops::ControlFlow;

use super::SourceContext;
use crate::{
    NodeVisitor, ProjectionError, ScratchGrant, ScratchRefusal, TypedFailureCapture, WireNode,
    WireSequence,
};

/// Delivers an admitted sequence view as the selected represented root.
pub fn project_represented_sequence<V: WireSequence, E>(
    context: &SourceContext<'_>,
    capture: &TypedFailureCapture,
    failure: &RefCell<Option<E>>,
    projection_error: impl Fn(ProjectionError) -> E,
    scratch_error: impl Fn(ScratchRefusal) -> E,
    construct: impl FnOnce() -> V,
    root: &mut NodeVisitor<'_>,
) -> ControlFlow<()> {
    match crate::projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
        Err(source) => {
            capture.retain_failure(failure, || projection_error(source), &projection_error);
            return ControlFlow::Break(());
        }
    }
    let reservation = context.reserve(
        1,
        (size_of::<V>()
            + size_of_val(&construct)
            + size_of_val(&projection_error)
            + size_of_val(&scratch_error)
            + size_of::<ScratchGrant<'_>>()
            + size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>()
            + size_of::<ControlFlow<()>>()) as u64,
    );
    match crate::projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
        Err(source) => {
            capture.retain_failure(failure, || projection_error(source), &projection_error);
            return ControlFlow::Break(());
        }
    }
    let _reservation = match reservation {
        Ok(grant) => grant,
        Err(source) => {
            capture.retain_failure(failure, || scratch_error(source), &projection_error);
            return ControlFlow::Break(());
        }
    };
    let sequence = construct();
    root(WireNode::Sequence(&sequence))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::with_typed_failure_scope;

    #[derive(Debug)]
    struct EmptySequence;
    impl WireSequence for EmptySequence {
        fn visit_elements(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }

    #[test]
    fn selected_sequence_retains_its_account_until_callback_returns() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let result = with_typed_failure_scope(|capture| {
            let failure = RefCell::<Option<std::io::Error>>::new(None);
            let flow = project_represented_sequence(
                &context,
                capture,
                &failure,
                |_| std::io::Error::from(std::io::ErrorKind::InvalidData),
                |_| std::io::Error::from(std::io::ErrorKind::OutOfMemory),
                || EmptySequence,
                &mut |node| {
                    assert!(matches!(node, WireNode::Sequence(_)));
                    assert!(account.retained() > 0);
                    ControlFlow::Continue(())
                },
            );
            assert!(flow.is_continue());
            assert!(failure.into_inner().is_none());
            Ok::<_, std::io::Error>(())
        });
        assert!(result.is_ok());
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn refused_sequence_admission_precedes_construction_and_root() {
        let account = LimitedScratchAccount::new(0);
        let context = SourceContext::charged(&account);
        let constructed = std::cell::Cell::new(false);
        let result = with_typed_failure_scope(|capture| {
            let failure = RefCell::<Option<std::io::Error>>::new(None);
            let flow = project_represented_sequence(
                &context,
                capture,
                &failure,
                |_| std::io::Error::from(std::io::ErrorKind::InvalidData),
                |_| std::io::Error::from(std::io::ErrorKind::OutOfMemory),
                || {
                    constructed.set(true);
                    EmptySequence
                },
                &mut |_| panic!("root after refused admission"),
            );
            assert!(flow.is_break());
            Err::<(), _>(failure.into_inner().expect("original admission failure"))
        });
        assert!(
            matches!(result, Err(crate::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::OutOfMemory)
        );
        assert!(!constructed.get());
        assert_eq!(account.retained(), 0);
    }
}
