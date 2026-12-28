use std::{error::Error, ops::ControlFlow};

use super::{EntranceFrame, ModelEntrance, ModelProjectionError};
use crate::traversal::protocol_slot::ProtocolSlot;
use crate::traversal::root_scope::Located;
use crate::{
    BufferedConsumption, BufferedSource, Projection, ScratchGrant, ScratchRefusal, SourceContext,
    SourceNode, SourceValue, StagedSource,
};

type RouteState<'call, 'account, E, State> = (
    for<'node, 'scope> fn(
        &mut State,
        ModelEntrance<'node, 'scope>,
    ) -> Result<Projection, ModelProjectionError<E>>,
    &'call mut State,
    &'call EntranceFrame<'account, E>,
);

fn direct<'call, 'account: 'call, E: Error + 'static, State: 'call>(
    state: RouteState<'call, 'account, E, State>,
) -> impl FnMut(SourceNode<'_>) -> ControlFlow<()> + 'call {
    move |source| match (state.0)(state.1, ModelEntrance::Direct(source)) {
        Ok(outcome) => outcome.into(),
        Err(source) => state.2.refuse(source),
    }
}

fn staged<'call, 'account: 'call, E: Error + 'static, State: 'call>(
    state: RouteState<'call, 'account, E, State>,
) -> impl FnMut(StagedSource<'_>) -> ControlFlow<()> + 'call {
    move |source| match (state.0)(state.1, ModelEntrance::Staged(source)) {
        Ok(outcome) => outcome.into(),
        Err(source) => state.2.refuse(source),
    }
}

fn acquired<'call, 'account: 'call, E: Error + 'static, State: 'call>(
    state: RouteState<'call, 'account, E, State>,
) -> impl FnMut(BufferedSource<'_>) -> ControlFlow<()> + 'call {
    move |source| match (state.0)(state.1, ModelEntrance::Acquired(source)) {
        Ok(outcome) => outcome.into(),
        Err(source) => state.2.refuse(source),
    }
}

fn callback_frame_bytes<
    'call,
    'account: 'call,
    E: Error + 'static,
    State: 'call,
    Callback,
    Constructor,
>(
    _: Constructor,
    result_bytes: usize,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(RouteState<'call, 'account, E, State>) -> Callback,
{
    crate::source::workspace_size::checked_workspace_size(
        0,
        &[
            size_of::<Constructor>(),
            size_of::<RouteState<'call, 'account, E, State>>(),
            size_of::<RouteState<'call, 'account, E, State>>(),
            size_of::<fn(RouteState<'call, 'account, E, State>) -> Callback>(),
            size_of::<Result<ControlFlow<(), ScratchGrant<'account>>, Located>>(),
            size_of::<Result<ControlFlow<(), ScratchGrant<'account>>, Located>>(),
            size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>(),
            size_of::<Result<ScratchGrant<'account>, Located>>(),
            size_of::<ScratchGrant<'account>>(),
            size_of::<ScratchGrant<'account>>(),
            result_bytes,
        ],
    )
}

const fn callback_result_bytes<E: Error + 'static>() -> usize {
    size_of::<(
        Result<Projection, ModelProjectionError<E>>,
        Result<Projection, ModelProjectionError<E>>,
    )>()
}

fn admit_callback_handoff<'call, 'account: 'call, E: Error + 'static, State: 'call, Callback>(
    context: &SourceContext<'account>,
    _: fn(RouteState<'call, 'account, E, State>) -> Callback,
) -> Result<ControlFlow<(), ScratchGrant<'account>>, Located> {
    crate::traversal::protocol_slot_transfer::admit_handoff::<Callback>(context)
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "every route ends with the same result type"
)]
fn select_route_result<E: Error + 'static>(
    frame: &EntranceFrame<'_, E>,
    result: Result<Projection, ModelProjectionError<E>>,
) -> Result<Projection, ModelProjectionError<E>> {
    match result {
        Ok(projection) => Ok(projection),
        Err(source) => Ok(frame.refuse(source).into()),
    }
}

fn finish_route_result<E: Error + 'static>(
    projected: Result<Projection, ModelProjectionError<E>>,
) -> Result<Projection, ModelProjectionError<E>> {
    match projected {
        Err(source) => Err(source),
        Ok(projection) => match crate::model_projection_checkpoint::<E>()? {
            ControlFlow::Continue(()) => Ok(projection),
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        },
    }
}

pub(super) fn project_direct<E: Error + 'static, S: SourceValue + ?Sized, State>(
    context: &SourceContext<'_>,
    source: &S,
    operation: for<'node, 'scope> fn(
        &mut State,
        ModelEntrance<'node, 'scope>,
    ) -> Result<Projection, ModelProjectionError<E>>,
    value: &mut State,
    frame: &EntranceFrame<'_, E>,
) -> Result<Projection, ModelProjectionError<E>> {
    match context.local_source_checkpoint()? {
        Some(ControlFlow::Continue(())) => {
            return project_direct_locally(context, source, operation, value, frame);
        }
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    let projected = {
        if crate::model_projection_checkpoint::<E>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let factory = crate::SourceProjectionBootstrap::<S>::factory_bytes()
            .map_err(ModelProjectionError::from)?;
        let bytes = callback_frame_bytes(direct::<E, State>, callback_result_bytes::<E>())?;
        let bootstrap = context.reserve(1, bytes);
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let _bootstrap = bootstrap?;
        let state = (operation, value, frame);
        let ControlFlow::Continue(handoff) = admit_callback_handoff(context, direct::<E, State>)
            .map_err(ModelProjectionError::from)?
        else {
            return Ok(Projection::Stopped);
        };
        let ControlFlow::Continue(mut callback) =
            ProtocolSlot::new_checked_in_from_state_transfer(context, 0, state, direct::<E, State>)
                .map_err(ModelProjectionError::from)?
        else {
            return Ok(Projection::Stopped);
        };
        if callback
            .finish_construction()
            .map_err(ModelProjectionError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        drop(handoff);
        if crate::model_projection_checkpoint::<E>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let factory_frame = match context.reserve(1, factory) {
            Ok(grant) => grant,
            Err(source) => return Ok(frame.refuse(source.into()).into()),
        };
        match crate::model_projection_checkpoint::<E>() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => return Ok(frame.refuse(source).into()),
        }
        let source_bootstrap = match crate::SourceProjectionBootstrap::new(context) {
            Ok(ControlFlow::Continue(bootstrap)) => bootstrap,
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => return Ok(frame.refuse(ModelProjectionError::from(source)).into()),
        };
        drop(factory_frame);
        match crate::model_projection_checkpoint::<E>() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => return Ok(frame.refuse(source).into()),
        }
        let projected = super::super::projection::project_source_located_in(
            source_bootstrap,
            source,
            &mut callback.resident.slot.value,
        )
        .map_err(ModelProjectionError::from);
        select_route_result(frame, projected)
    };
    finish_route_result(projected)
}

/// The route of an account that keeps its source checkpoint local: one frame holds the whole delivery.
fn project_direct_locally<E: Error + 'static, S: SourceValue + ?Sized, State>(
    context: &SourceContext<'_>,
    source: &S,
    operation: for<'node, 'scope> fn(
        &mut State,
        ModelEntrance<'node, 'scope>,
    ) -> Result<Projection, ModelProjectionError<E>>,
    value: &mut State,
    frame: &EntranceFrame<'_, E>,
) -> Result<Projection, ModelProjectionError<E>> {
    let bytes = local_callback_bytes(direct::<E, State>)?;
    let root = super::super::projection::local_source_root_bytes()?;
    let bytes = crate::checked_workspace_size(
        bytes
            .checked_add(root)
            .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)?,
        &[
            size_of::<(&SourceContext<'_>, &S)>(),
            size_of::<SourceNode<'_>>(),
        ],
    )?;
    let projected = context.with_local_scratch(
        bytes,
        || {
            if context
                .require_local_source_checkpoint()
                .map_err(crate::traversal::root_scope::record_fault)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let mut consume = direct((operation, value, frame));
            let mut deliver = |node: SourceNode<'_>| match context.require_local_source_checkpoint()
            {
                Ok(ControlFlow::Continue(())) => consume(node),
                Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                Err(source) => {
                    frame.refuse(crate::traversal::root_scope::record_fault(source).into())
                }
            };
            let proposed = super::super::projection::project_source_located(source, &mut deliver)
                .map_err(ModelProjectionError::from);
            select_route_result(frame, proposed)
        },
        ModelProjectionError::from,
    )?;
    finish_route_result(Ok(match projected {
        ControlFlow::Continue(projected) => projected,
        ControlFlow::Break(()) => Projection::Stopped,
    }))
}

pub(super) fn project_staged<E: Error + 'static, S: SourceValue + ?Sized, State>(
    context: &SourceContext<'_>,
    source: &S,
    operation: for<'node, 'scope> fn(
        &mut State,
        ModelEntrance<'node, 'scope>,
    ) -> Result<Projection, ModelProjectionError<E>>,
    value: &mut State,
    frame: &EntranceFrame<'_, E>,
) -> Result<Projection, ModelProjectionError<E>> {
    match context.local_source_checkpoint()? {
        Some(ControlFlow::Continue(())) => {
            return project_staged_locally(context, source, operation, value, frame);
        }
        Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        None => {}
    }
    let projected = {
        if crate::model_projection_checkpoint::<E>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let bytes = callback_frame_bytes(staged::<E, State>, 0)?;
        let bootstrap = context.reserve(1, bytes);
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let bootstrap = bootstrap?;
        let state = (operation, value, frame);
        let ControlFlow::Continue(handoff) = admit_callback_handoff(context, staged::<E, State>)
            .map_err(ModelProjectionError::from)?
        else {
            return Ok(Projection::Stopped);
        };
        let ControlFlow::Continue(mut callback) = ProtocolSlot::new_checked_in_from_state_transfer(
            context,
            callback_result_bytes::<E>(),
            state,
            staged::<E, State>,
        )
        .map_err(ModelProjectionError::from)?
        else {
            return Ok(Projection::Stopped);
        };
        if callback
            .finish_construction()
            .map_err(ModelProjectionError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        drop(handoff);
        if crate::model_projection_checkpoint::<E>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        drop(bootstrap);
        if crate::model_projection_checkpoint::<E>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let support_bytes = match super::super::staged::caller_support_bytes() {
            Ok(bytes) => bytes,
            Err(source) => return Ok(frame.refuse(ModelProjectionError::from(source)).into()),
        };
        let support = match context.reserve(1, support_bytes) {
            Ok(grant) => grant,
            Err(source) => return Ok(frame.refuse(source.into()).into()),
        };
        match crate::model_projection_checkpoint::<E>() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => return Ok(frame.refuse(source).into()),
        }
        let projected = super::super::staged::stage_source_in(
            context,
            source,
            &mut callback.resident.slot.value,
        )
        .map_err(ModelProjectionError::from);
        let projected = select_route_result(frame, projected);
        drop(support);
        projected
    };
    finish_route_result(projected)
}

fn project_staged_locally<E: Error + 'static, S: SourceValue + ?Sized, State>(
    context: &SourceContext<'_>,
    source: &S,
    operation: for<'node, 'scope> fn(
        &mut State,
        ModelEntrance<'node, 'scope>,
    ) -> Result<Projection, ModelProjectionError<E>>,
    value: &mut State,
    frame: &EntranceFrame<'_, E>,
) -> Result<Projection, ModelProjectionError<E>> {
    let bytes = local_callback_bytes(staged::<E, State>)?;
    let projected = context.with_local_scratch(
        bytes,
        || {
            let mut callback = staged((operation, value, frame));
            let projected =
                super::super::staged::stage_source_locally(context, source, &mut callback)
                    .map_err(ModelProjectionError::from);
            select_route_result(frame, projected)
        },
        ModelProjectionError::from,
    )?;
    finish_route_result(Ok(match projected {
        ControlFlow::Continue(output) => output,
        ControlFlow::Break(()) => Projection::Stopped,
    }))
}

fn local_callback_bytes<
    'call,
    'account: 'call,
    E: Error + 'static,
    State: 'call,
    Callback,
    Constructor,
>(
    _: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(RouteState<'call, 'account, E, State>) -> Callback,
{
    crate::checked_workspace_size(
        0,
        &[
            size_of::<RouteState<'call, 'account, E, State>>(),
            size_of::<Callback>(),
            size_of::<Result<Projection, ModelProjectionError<E>>>(),
            size_of::<Result<ControlFlow<(), Projection>, ModelProjectionError<E>>>(),
        ],
    )
}

pub(super) fn project_acquired<E: Error + 'static, S: SourceValue + ?Sized, State>(
    context: &SourceContext<'_>,
    source: &S,
    consumption: Option<BufferedConsumption>,
    operation: for<'node, 'scope> fn(
        &mut State,
        ModelEntrance<'node, 'scope>,
    ) -> Result<Projection, ModelProjectionError<E>>,
    value: &mut State,
    frame: &EntranceFrame<'_, E>,
) -> Result<Projection, ModelProjectionError<E>> {
    let projected = {
        if crate::model_projection_checkpoint::<E>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let bytes = callback_frame_bytes(acquired::<E, State>, 0)?;
        let bootstrap = context.reserve(1, bytes);
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let bootstrap = bootstrap?;
        let state = (operation, value, frame);
        let ControlFlow::Continue(handoff) = admit_callback_handoff(context, acquired::<E, State>)
            .map_err(ModelProjectionError::from)?
        else {
            return Ok(Projection::Stopped);
        };
        let ControlFlow::Continue(mut callback) = ProtocolSlot::new_checked_in_from_state_transfer(
            context,
            callback_result_bytes::<E>(),
            state,
            acquired::<E, State>,
        )
        .map_err(ModelProjectionError::from)?
        else {
            return Ok(Projection::Stopped);
        };
        if callback
            .finish_construction()
            .map_err(ModelProjectionError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        drop(handoff);
        if crate::model_projection_checkpoint::<E>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        drop(bootstrap);
        if crate::model_projection_checkpoint::<E>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let projected = super::super::buffered::acquire_source_in(
            context,
            source,
            consumption,
            &mut callback.resident.slot.value,
        )
        .map_err(ModelProjectionError::from);
        select_route_result(frame, projected)
    };
    finish_route_result(projected)
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, convert::Infallible};

    use super::*;
    use crate::SourceVisitor;
    use crate::source::test_support::LimitedScratchAccount;

    #[test]
    fn acquired_route_keeps_the_occurrence_from_preparation_retirement() {
        use crate::{ReleaseToken, ScratchAccount, SourceScratchReceipt};

        #[derive(Debug)]
        struct ReleaseFault {
            memory: LimitedScratchAccount,
            preparation: Cell<Option<u64>>,
            released: Cell<bool>,
        }

        impl ScratchAccount for ReleaseFault {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                self.memory.reserve(count, size)
            }

            fn release(&self, token: ReleaseToken, count: u64, size: u64) {
                self.memory.release(token, count, size);
                if self.preparation.get() == Some(size) && count == 1 {
                    self.preparation.set(None);
                    self.released.set(true);
                    crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
                }
            }

            fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
                self.memory.admit_entries(count)
            }
        }

        #[derive(Debug)]
        struct SourceWithoutEffects;

        impl SourceValue for SourceWithoutEffects {
            fn buffered_consumption(&self) -> BufferedConsumption {
                panic!("preparation retirement prevents the metadata call")
            }

            fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                panic!("preparation retirement prevents the provider call")
            }
        }

        type Domain = std::io::Error;
        let account = ReleaseFault {
            memory: LimitedScratchAccount::new(u64::MAX),
            preparation: Cell::new(None),
            released: Cell::new(false),
        };
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let ControlFlow::Continue(frame) = EntranceFrame::<Domain>::new(&context).unwrap() else {
            panic!("entrance frame stopped");
        };
        let preparation = callback_frame_bytes(acquired::<Domain, ()>, 0).unwrap();
        account.preparation.set(Some(preparation));
        let result = crate::with_source_occurrence(17, || {
            project_acquired(
                &context,
                &SourceWithoutEffects,
                None,
                |(), _| panic!("preparation retirement prevents construction"),
                &mut (),
                &frame,
            )
        });
        assert!(
            matches!(
                result,
                Err(ModelProjectionError::Occurrence {
                    index: 17,
                    source: crate::ProjectionError::ZeroRoot,
                })
            ),
            "{result:?}"
        );
        assert!(account.released.get());
        drop(frame);
        assert_eq!(account.memory.retained(), 32);
        drop(sibling);
        assert_eq!(account.memory.retained(), 0);
    }

    #[test]
    fn selected_route_error_survives_callback_grant_release() {
        use crate::{ReleaseToken, ScratchAccount};

        #[derive(Debug)]
        struct ReleaseAttempt {
            armed: Cell<bool>,
            attempted: Cell<bool>,
            saw_stop: Cell<bool>,
        }
        impl ScratchAccount for ReleaseAttempt {
            fn reserve(
                &self,
                _: u64,
                _: u64,
            ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
                Ok(crate::SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                if self.armed.replace(false) {
                    self.attempted.set(true);
                    self.saw_stop
                        .set(crate::traversal::typed_failure_scope::pending_typed_failure());
                    crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }
        fn operation(
            _: &mut (),
            _: ModelEntrance<'_, '_>,
        ) -> Result<Projection, ModelProjectionError<std::io::Error>> {
            panic!("the selected failure stops the operation")
        }

        let root_scope = crate::traversal::root_scope::RootScope::enter();
        let account = ReleaseAttempt {
            armed: Cell::new(false),
            attempted: Cell::new(false),
            saw_stop: Cell::new(false),
        };
        let context = SourceContext::charged(&account);
        let ControlFlow::Continue(frame) = EntranceFrame::<std::io::Error>::new(&context).unwrap()
        else {
            panic!("unexpected entrance stop")
        };
        let bootstrap = context
            .reserve(
                1,
                callback_frame_bytes(
                    direct::<std::io::Error, ()>,
                    callback_result_bytes::<std::io::Error>(),
                )
                .unwrap(),
            )
            .unwrap();
        let mut value = ();
        let state = (operation as _, &mut value, &frame);
        let ControlFlow::Continue(handoff) =
            admit_callback_handoff(&context, direct::<std::io::Error, ()>).unwrap()
        else {
            panic!("unexpected handoff stop")
        };
        let ControlFlow::Continue(mut callback) = ProtocolSlot::new_checked_in_from_state_transfer(
            &context,
            0,
            state,
            direct::<std::io::Error, ()>,
        )
        .unwrap() else {
            panic!("unexpected callback stop")
        };
        assert!(callback.finish_construction().unwrap().is_continue());
        drop(handoff);
        let projected = select_route_result(
            &frame,
            Err(ModelProjectionError::Domain {
                source: std::io::Error::from(std::io::ErrorKind::UnexpectedEof),
            }),
        );
        account.armed.set(true);
        drop(callback);
        drop(bootstrap);
        assert!(account.attempted.get());
        assert!(account.saw_stop.get());
        assert!(crate::traversal::root_scope::pending_fault().is_none());
        let result = frame.finish(projected);
        assert!(
            matches!(result, Err(ModelProjectionError::Domain { source }) if source.kind() == std::io::ErrorKind::UnexpectedEof)
        );
        drop(root_scope);
        assert_eq!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        );
    }

    #[derive(Debug, Default)]
    struct Source(Cell<usize>);
    impl SourceValue for Source {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            self.0.set(self.0.get() + 1);
            visitor(SourceNode::Null)
        }
    }

    fn forbidden(
        _: &mut (),
        _: ModelEntrance<'_, '_>,
    ) -> Result<Projection, ModelProjectionError<Infallible>> {
        panic!("unadmitted operation")
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "the signature of the callback it stands for"
    )]
    fn count(
        state: &mut usize,
        _: ModelEntrance<'_, '_>,
    ) -> Result<Projection, ModelProjectionError<Infallible>> {
        *state += 1;
        Ok(Projection::Completed)
    }

    #[test]
    fn direct_callback_bootstrap_refusal_precedes_provider_and_operation() {
        let measurement = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&measurement);
        let ControlFlow::Continue(frame) = EntranceFrame::<Infallible>::new(&context).unwrap()
        else {
            panic!("unexpected stop")
        };
        let entrance_bytes = measurement.retained();
        drop(frame);
        let callback_bytes = callback_frame_bytes(
            direct::<Infallible, ()>,
            callback_result_bytes::<Infallible>(),
        )
        .unwrap();
        let account = LimitedScratchAccount::new(32 + entrance_bytes + callback_bytes - 1);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let ControlFlow::Continue(frame) = EntranceFrame::<Infallible>::new(&context).unwrap()
        else {
            panic!("unexpected stop")
        };
        let source = Source::default();
        let outcome = project_direct(&context, &source, forbidden, &mut (), &frame);
        assert!(matches!(
            outcome,
            Err(ModelProjectionError::Scratch(ScratchRefusal))
        ));
        assert_eq!(source.0.get(), 0);
        assert_eq!(account.retained(), 32 + entrance_bytes);
        drop(frame);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn direct_callback_progress_releases_its_own_admission() {
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let ControlFlow::Continue(frame) = EntranceFrame::<Infallible>::new(&context).unwrap()
        else {
            panic!("unexpected stop")
        };
        let retained = account.retained();
        let source = Source::default();
        let mut effects = 0;
        let outcome = project_direct(&context, &source, count, &mut effects, &frame);
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert_eq!(source.0.get(), 1);
        assert_eq!(effects, 1);
        assert_eq!(account.retained(), retained);
        drop(frame);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
