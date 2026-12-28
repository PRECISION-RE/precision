use std::error::Error;
use std::ops::ControlFlow;

use super::state::VisitationState;
use crate::{Projection, ProjectionVisitError};

#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct VisitationOutcomes<Domain: Error + 'static> {
    pub(super) produced: Option<ControlFlow<()>>,
    completed: Option<Result<Projection, ProjectionVisitError<Domain>>>,
}

impl<Domain: Error + 'static> VisitationOutcomes<Domain> {
    pub(super) fn new() -> Self {
        Self::builder().build()
    }

    #[expect(
        clippy::expect_used,
        reason = "each private result is assigned immediately before its consuming read"
    )]
    pub(super) fn finish(
        &mut self,
        state: &VisitationState<'_, Domain>,
    ) -> Result<Projection, ProjectionVisitError<Domain>> {
        let produced = self
            .produced
            .take()
            .expect("the producer result is initialized");
        self.completed = Some(state.finish(produced));
        self.completed
            .take()
            .expect("the visitation result is initialized")
    }
}
