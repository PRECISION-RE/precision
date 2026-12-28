use std::ops::ControlFlow;

use super::state::RootProtocolState;
use crate::traversal::root_scope::Located;
use crate::{Projection, ProjectionError};

/// Producer reply retained until the common protocol selects its outcome.
pub(super) enum RootProtocolOutcomes<Error> {
    Empty,
    Produced(Result<ControlFlow<()>, Error>),
}

impl<Error> RootProtocolOutcomes<Error> {
    pub(super) fn new() -> Self {
        Self::Empty
    }

    pub(super) fn produce(&mut self, produced: Result<ControlFlow<()>, Error>) {
        *self = Self::Produced(produced);
    }

    pub(super) fn transfer_bytes() -> Result<usize, ProjectionError> {
        Self::transfer_bytes_for::<Located>()
    }

    pub(super) fn transfer_bytes_for<Fault>() -> Result<usize, ProjectionError> {
        type Reply<Error, Fault> = Result<Result<Projection, Error>, Fault>;
        let checking = crate::checked_workspace_size(
            0,
            &[
                size_of::<Result<ControlFlow<()>, Error>>(),
                size_of::<Option<Fault>>(),
            ],
        )?;
        let selecting = crate::checked_workspace_size(
            0,
            &[
                size_of::<Result<ControlFlow<()>, Error>>(),
                size_of::<Reply<Error, Fault>>(),
            ],
        )?;
        let projecting = crate::checked_workspace_size(
            0,
            &[
                size_of::<Result<Projection, ProjectionError>>(),
                size_of::<Reply<Error, Fault>>(),
            ],
        )?;
        let returning = crate::checked_workspace_size(
            0,
            &[
                size_of::<Reply<Error, Fault>>(),
                size_of::<Reply<Error, Fault>>(),
            ],
        )?;
        // Taking the original producer reply vacates the resident slot.
        // A completed result is transferred directly after selecting the cause.
        usize::try_from(
            checking
                .max(selecting)
                .max(projecting)
                .max(returning)
                .max(size_of::<Self>() as u64),
        )
        .map_err(|_| ProjectionError::WorkspaceSizeOverflow)
    }

    #[expect(
        clippy::unreachable,
        reason = "every return of the producer is stored before completion"
    )]
    pub(super) fn finish(
        &mut self,
        state: &RootProtocolState,
    ) -> Result<Result<Projection, Error>, Located> {
        // Every normal producer return is stored before completion starts.
        let Self::Produced(produced) = std::mem::replace(self, Self::Empty) else {
            unreachable!("the producer result is initialized")
        };
        state.finish(produced)
    }
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use super::{RootProtocolOutcomes, RootProtocolState};
    use crate::Projection;

    #[test]
    fn phase_preserves_a_borrowed_producer_error() {
        let state = RootProtocolState::new();
        let message = String::from("producer refusal");
        let mut outcomes = RootProtocolOutcomes::new();
        outcomes.produce(Err(message.as_str()));
        assert!(matches!(outcomes, RootProtocolOutcomes::Produced(_)));
        assert_eq!(outcomes.finish(&state), Ok(Err("producer refusal")));
        assert!(matches!(outcomes, RootProtocolOutcomes::Empty));
    }

    #[test]
    fn phase_completes_one_delivered_root() {
        let state = RootProtocolState::new();
        let mut outcomes = RootProtocolOutcomes::<std::convert::Infallible>::new();
        let admit = |_| Ok::<_, crate::ScratchRefusal>(());
        let flow = state.delivery(&admit)(&mut || ControlFlow::Continue(()));
        outcomes.produce(Ok(flow));
        assert_eq!(outcomes.finish(&state), Ok(Ok(Projection::Completed)));
        assert!(matches!(outcomes, RootProtocolOutcomes::Empty));
    }
}
