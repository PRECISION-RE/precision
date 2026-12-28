use std::{error::Error, ops::ControlFlow};

use super::state::VisitationState;
use crate::traversal::protocol_slot::reserve_checked_workspace;
use crate::traversal::root_scope::{Located, record_located};
use crate::{ScratchGrant, SourceContext};

/// One admitted visitation delivery and its original account.
pub(crate) struct VisitationDelivery<'scope, 'account, Domain: Error + 'static> {
    pub(super) state: &'scope VisitationState<'scope, Domain>,
    pub(super) context: &'scope SourceContext<'account>,
}

impl<'account, Domain: Error + 'static> VisitationDelivery<'_, 'account, Domain> {
    /// Sizes the producer's call into position admission before any position exists.
    pub(crate) fn position_entry_bytes(constructor: usize, visit: usize) -> usize {
        // The enclosing visitation retains the checked admission reply.
        // That reply is vacant while the producer prepares its positions.
        size_of::<(&Self, usize, &SourceContext<'account>, u64)>()
            .saturating_add(constructor)
            .saturating_add(visit)
    }

    /// Admits the position state and its transfer before releasing the producer entry.
    pub(crate) fn prepare_positions<State, Callback, Target>(
        &self,
        constructor: impl FnOnce(State) -> Callback,
        visit: impl FnOnce(Target, &mut Callback) -> ControlFlow<()>,
    ) -> Result<ControlFlow<(), ScratchGrant<'account>>, Located> {
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // The entry reply holds the new grant until the producer retires
        // bootstrap. That resident grant slot then holds this preparation.
        let bytes = crate::checked_workspace_size(
            0,
            &[
                size_of::<State>(),
                size_of_val(&constructor),
                size_of::<Target>(),
                size_of_val(&visit),
            ],
        )
        .map_err(record_located)?;
        reserve_checked_workspace(self.context, bytes)
    }

    pub(crate) fn visit_positions<State, Callback, Target>(
        &self,
        preparation: ScratchGrant<'account>,
        additional_bytes: usize,
        state: State,
        constructor: impl FnOnce(State) -> Callback,
        target: Target,
        visit: impl FnOnce(Target, &mut Callback) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let phases = crate::checked_workspace_size(
            0,
            &[size_of::<Callback>(), size_of::<ScratchGrant<'account>>()],
        )
        .and_then(|callback| {
            crate::checked_workspace_size(
                0,
                &[
                    additional_bytes,
                    size_of::<Target>(),
                    size_of_val(&visit),
                    size_of::<ControlFlow<()>>(),
                ],
            )
            .map(|walk| (callback, walk))
        });
        let (callback_bytes, walk_bytes) = match phases {
            Ok(bytes) => bytes,
            Err(source) => {
                record_located(source);
                return ControlFlow::Break(());
            }
        };
        let Ok(ControlFlow::Continue(resident)) =
            reserve_checked_workspace(self.context, callback_bytes)
        else {
            return ControlFlow::Break(());
        };
        let mut callback = constructor(state);
        drop(preparation);
        if !matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) {
            return ControlFlow::Break(());
        }
        // Preparation has released the resident slot it inherited from
        // bootstrap. The walk takes ownership of that slot.
        let Ok(ControlFlow::Continue(walk)) = reserve_checked_workspace(self.context, walk_bytes)
        else {
            return ControlFlow::Break(());
        };
        let outcome = visit(target, &mut callback);
        drop(callback);
        drop(walk);
        drop(resident);
        if matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) {
            outcome
        } else {
            ControlFlow::Break(())
        }
    }

    /// Delivers one event whose state and invocation arguments are held by the caller.
    pub(crate) fn deliver_event(
        &self,
        visit: impl FnOnce() -> Result<ControlFlow<()>, Domain>,
    ) -> ControlFlow<()> {
        self.state.deliver_event_in(visit, self.context)
    }
}
