use std::{cell::Cell, convert::Infallible, error::Error, ops::ControlFlow};

use crate::source::indexed_source_visitation::IndexedSourceVisitation;
use crate::source::publication_loan::PublicationScope;
use crate::traversal::visitation_protocol::VisitationState;
use crate::{
    ObjectModelError, Projection, ProjectionVisitError, SourceContext, TypedFailureCapture,
};

/// Relays a visited occurrence's cause to the caller before the producer resumes.
pub(super) struct LocalDelivery<'scope, 'account, State, Domain: Error + 'static> {
    context: &'scope SourceContext<'account>,
    capture: &'scope TypedFailureCapture,
    indexed: IndexedSourceVisitation,
    visitation: VisitationState<'scope, Infallible>,
    failure: fn(&mut State, ObjectModelError<Domain>),
    published: Cell<bool>,
}

impl<'scope, 'account, State, Domain: Error + 'static>
    LocalDelivery<'scope, 'account, State, Domain>
{
    pub(super) fn new(
        context: &'scope SourceContext<'account>,
        capture: &'scope TypedFailureCapture,
        failure: fn(&mut State, ObjectModelError<Domain>),
    ) -> Self {
        Self {
            context,
            capture,
            indexed: IndexedSourceVisitation::default(),
            visitation: VisitationState::with_capture(capture),
            failure,
            published: Cell::new(false),
        }
    }

    pub(super) fn deliver(
        &self,
        state: &mut State,
        mut visit: impl FnMut(&IndexedSourceVisitation, &mut State) -> Result<ControlFlow<()>, Domain>,
    ) -> ControlFlow<()> {
        self.visitation.deliver_local(self.context, &mut || {
            // Reserve the previously admitted publication slot for the
            // visitor only until its own typed verdict becomes available.
            let completed = if let Some(scope) = PublicationScope::enter(
                self.context,
                super::preparation::publication_bytes::<Domain>(),
                size_of::<Result<ControlFlow<()>, Domain>>(),
            ) {
                let completed = visit(&self.indexed, state);
                drop(scope);
                completed
            } else {
                visit(&self.indexed, state)
            };
            let source = match completed {
                Ok(flow) => return Ok(flow),
                Err(source) => source,
            };
            let selected = match self.capture.capture() {
                Ok(true) => ProjectionVisitError::Visitor { source },
                Ok(false) => return Ok(ControlFlow::Break(())),
                Err(source) => ProjectionVisitError::Projection { source },
            };
            let source = self.indexed.failure(selected);
            self.published.set(true);
            (self.failure)(state, ObjectModelError::Members(source));
            Ok(ControlFlow::Break(()))
        })
    }

    pub(super) fn finish(
        self,
        state: &mut State,
        produced: ControlFlow<()>,
        finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
    ) -> Projection {
        if self.published.get() {
            return Projection::Stopped;
        }
        let outcome = self
            .visitation
            .finish(produced)
            .map_err(|failure| match failure {
                ProjectionVisitError::Projection { source } => {
                    ProjectionVisitError::Projection { source }
                }
                ProjectionVisitError::Visitor { source } => match source {},
            });
        let outcome = self
            .indexed
            .finish(outcome)
            .map_err(ObjectModelError::Members);
        super::preparation::finish_invocation(self.capture, state, outcome, finish, self.failure)
    }
}
