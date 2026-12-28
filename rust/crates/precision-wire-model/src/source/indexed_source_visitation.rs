use crate::{CollectionSourceError, Projection, ProjectionVisitError};
use std::{cell::Cell, error::Error, ops::ControlFlow};

#[derive(Default)]
pub(super) struct IndexedSourceVisitation {
    index: Cell<usize>,
    failed_index: Cell<Option<usize>>,
}

impl IndexedSourceVisitation {
    pub(super) fn visit_member_state<'source, State, E>(
        &self,
        state: &mut State,
        visitor: for<'text> fn(
            &mut State,
            crate::WireText<'text>,
            super::SourceOccurrence<'source>,
        ) -> Result<ControlFlow<()>, E>,
        name: crate::WireText<'_>,
        occurrence: super::SourceOccurrence<'source>,
    ) -> Result<ControlFlow<()>, E> {
        let scope = crate::traversal::root_scope::enter_occurrence(self.index.get());
        let outcome = visitor(state, name, occurrence);
        drop(scope);
        self.complete_visit(&outcome);
        outcome
    }

    pub(super) fn visit_element_state<'source, State, E>(
        &self,
        state: &mut State,
        visitor: fn(&mut State, super::SourceOccurrence<'source>) -> Result<ControlFlow<()>, E>,
        occurrence: super::SourceOccurrence<'source>,
    ) -> Result<ControlFlow<()>, E> {
        let scope = crate::traversal::root_scope::enter_occurrence(self.index.get());
        let outcome = visitor(state, occurrence);
        drop(scope);
        self.complete_visit(&outcome);
        outcome
    }

    pub(super) fn visit<E>(
        &self,
        operation: impl FnOnce() -> Result<ControlFlow<()>, E>,
    ) -> Result<ControlFlow<()>, E> {
        let outcome = crate::traversal::root_scope::with_occurrence(self.index.get(), operation);
        self.complete_visit(&outcome);
        outcome
    }

    fn complete_visit<E>(&self, outcome: &Result<ControlFlow<()>, E>) {
        if outcome.is_err() {
            self.failed_index.set(Some(self.index.get()));
        } else {
            self.index.set(self.index.get() + 1);
        }
    }
    pub(super) fn finish<E: Error + 'static>(
        &self,
        outcome: Result<Projection, ProjectionVisitError<E>>,
    ) -> Result<Projection, CollectionSourceError<E>> {
        outcome.map_err(|source| self.failure(source))
    }

    pub(super) fn failure<E: Error + 'static>(
        &self,
        cause: ProjectionVisitError<E>,
    ) -> CollectionSourceError<E> {
        match cause {
            ProjectionVisitError::Visitor { source } => CollectionSourceError::Element {
                index: self.index.get(),
                source,
            },
            ProjectionVisitError::Projection { source } => match self.failed_index.get() {
                Some(index) => CollectionSourceError::Projection { index, source },
                None => CollectionSourceError::Producer(source),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_failure_keeps_its_occurrence_after_prior_success() {
        let state = IndexedSourceVisitation::default();
        assert!(
            state
                .visit(|| Ok::<_, std::io::Error>(ControlFlow::Continue(())))
                .unwrap()
                .is_continue()
        );
        let source = state
            .visit(|| {
                Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::UnexpectedEof))
            })
            .unwrap_err();
        let outcome = state.finish(Err(ProjectionVisitError::Visitor { source }));
        assert!(
            matches!(outcome, Err(CollectionSourceError::Element { index: 1, source }) if source.kind() == std::io::ErrorKind::UnexpectedEof)
        );
    }
}
