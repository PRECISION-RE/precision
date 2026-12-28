use std::error::Error;
use std::ops::ControlFlow;

use super::{
    CollectionSourceError, SourceNode, SourceSequence, visit_source_element_occurrences,
    visit_source_element_occurrences_in,
};
use crate::Projection;

/// Visits every scoped element while retaining the first typed failure.
///
/// # Errors
/// Original element failure or a root/collection protocol violation.
pub fn visit_source_sequence<E: Error + 'static>(
    sequence: &SourceSequence<'_>,
    visitor: &mut impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, CollectionSourceError<E>> {
    visit_source_element_occurrences(sequence, &mut |_, node| visitor(node))
}

/// Visits scoped elements with state admitted by the source account.
///
/// # Errors
/// Original workspace, element or traversal failure.
pub fn visit_source_sequence_in<E: Error + 'static>(
    context: &crate::SourceContext<'_>,
    sequence: &SourceSequence<'_>,
    visitor: &mut impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
) -> Result<Projection, CollectionSourceError<E>> {
    visit_source_element_occurrences_in(context, sequence, &mut |_, node| visitor(node))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::{LimitedScratchAccount, NestedProvider};
    use std::{cell::Cell, convert::Infallible};

    #[test]
    fn admitted_sequence_refusal_precedes_element_projection() {
        let account = LimitedScratchAccount::new(1);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let provider = NestedProvider::default();
        let visited = Cell::new(false);
        let mut outcome = None;
        let _ = crate::source_sequence_root(&provider, &mut |node| {
            let SourceNode::Sequence(sequence) = node else {
                panic!("sequence root")
            };
            outcome = Some(visit_source_sequence_in(&context, sequence, &mut |_| {
                visited.set(true);
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            }));
            ControlFlow::Continue(())
        });
        assert!(matches!(
            outcome.unwrap(),
            Err(CollectionSourceError::Producer(
                crate::ProjectionError::Scratch(_)
            ))
        ));
        assert!(!visited.get());
        assert_eq!(provider.calls.get(), 0);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);

        let account = LimitedScratchAccount::new(u64::MAX);
        let context = crate::SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let mut outcome = None;
        let _ = crate::source_sequence_root(&provider, &mut |node| {
            let SourceNode::Sequence(sequence) = node else {
                panic!("sequence root")
            };
            outcome = Some(visit_source_sequence_in(&context, sequence, &mut |_| {
                visited.set(true);
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            }));
            ControlFlow::Continue(())
        });
        assert!(matches!(outcome.unwrap(), Ok(Projection::Completed)));
        assert!(visited.get());
        assert_eq!(provider.calls.get(), 1);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
