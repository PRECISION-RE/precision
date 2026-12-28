use std::{convert::Infallible, marker::PhantomData, ops::ControlFlow};

use crate::traversal::root_protocol::{RootDelivery, try_root_protocol_from_state_in};
use crate::traversal::root_scope::{Located, RootScope, record_located};
use crate::{Projection, ScopedSourceScratchReceipt, ScratchGrant, ScratchRefusal, SourceContext};

/// The builder once the context is set, then each later member of it in turn.
type ContextSet = root_projection_preparation_builder::SetContext;
type ConstructionSet = root_projection_preparation_builder::SetConstruction<ContextSet>;
type FrameSet = root_projection_preparation_builder::SetFrame<ConstructionSet>;
type ScopeSet = root_projection_preparation_builder::SetScope<FrameSet>;

#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(in crate::source) struct RootProjectionPreparation<'context, 'account, State, Producer> {
    context: &'context SourceContext<'account>,
    construction: Option<ScratchGrant<'account>>,
    frame: ScratchGrant<'account>,
    scope: RootScope,
    #[builder(skip = PhantomData)]
    marker: PhantomData<fn(State) -> Producer>,
}

pub(in crate::source) fn preparation_bootstrap_bytes<State, Producer, Constructor>(
    _: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(State) -> Producer,
{
    type Grant<'account> = ScratchGrant<'account>;
    const {
        super::workspace_size::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<
                    Result<
                        ControlFlow<(), RootProjectionPreparation<'_, '_, State, Producer>>,
                        Located,
                    >,
                >(),
                size_of::<
                    Result<
                        ControlFlow<(), RootProjectionPreparation<'_, '_, State, Producer>>,
                        Located,
                    >,
                >(),
                size_of::<Result<Grant<'_>, ScratchRefusal>>(),
                size_of::<Result<Grant<'_>, Located>>(),
                size_of::<Grant<'_>>(),
                size_of::<Option<Grant<'_>>>(),
                size_of::<&SourceContext<'_>>(),
                size_of::<Result<u64, Located>>(),
                size_of::<Result<u64, Located>>(),
                size_of::<u64>(),
                size_of::<u64>(),
                size_of::<usize>(),
                size_of::<usize>(),
            ],
        )
    }
}

pub(in crate::source) fn return_bootstrap_bytes() -> Result<u64, crate::ProjectionError> {
    type Grant<'account> = ScopedSourceScratchReceipt<'account>;
    const {
        super::workspace_size::checked_workspace_size(
            0,
            &[
                size_of::<Option<Result<Grant<'_>, ScratchRefusal>>>(),
                size_of::<Result<Option<Grant<'_>>, ScratchRefusal>>(),
                size_of::<Result<ControlFlow<(), Option<Grant<'_>>>, Located>>(),
                size_of::<Result<ControlFlow<(), Option<Grant<'_>>>, Located>>(),
                size_of::<Option<Grant<'_>>>(),
                size_of::<&SourceContext<'_>>(),
                size_of::<Result<u64, crate::ProjectionError>>(),
                size_of::<u64>(),
                size_of::<usize>(),
            ],
        )
    }
}

pub(in crate::source) fn bootstrap_bytes<State, Producer, Constructor>(
    constructor: Constructor,
) -> Result<u64, crate::ProjectionError>
where
    Constructor: FnOnce(State) -> Producer,
{
    Ok(preparation_bootstrap_bytes(constructor)?.max(return_bootstrap_bytes()?))
}

impl<'context, 'account, State, Producer>
    RootProjectionPreparation<'context, 'account, State, Producer>
where
    Producer: FnOnce(&mut RootDelivery<'_>) -> Result<ControlFlow<()>, Infallible>,
{
    pub(in crate::source) fn new(
        context: &'context SourceContext<'account>,
    ) -> Result<ControlFlow<(), Self>, Located> {
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let scope = RootScope::enter();
        let builder_bytes = Self::builder_bytes()?;
        let (construction_bytes, invocation_bytes) = Self::frame_bytes(builder_bytes)?;
        let construction = context
            .reserve(1, construction_bytes)
            .map_err(|source| record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let construction = construction?;
        let invocation = context
            .reserve(1, invocation_bytes)
            .map_err(|source| record_located(source.into()));
        if crate::traversal::projection_checkpoint_located()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let preparation = Self::builder()
            .context(context)
            .construction(construction)
            .frame(invocation?)
            .scope(scope)
            .build();
        Ok(ControlFlow::Continue(preparation))
    }

    /// Bytes of the construction frame, then of the invocation frame, once the builder states are sized.
    fn frame_bytes(builder_bytes: u64) -> Result<(u64, u64), Located> {
        let handoff_bytes = super::workspace_size::checked_workspace_size(
            0,
            &[
                size_of::<Self>(),
                size_of::<Option<ScratchGrant<'account>>>(),
                size_of::<Option<ScratchGrant<'account>>>(),
                size_of::<Result<ControlFlow<()>, Located>>(),
                size_of::<Result<ControlFlow<()>, Located>>(),
            ],
        )
        .map_err(record_located)?;
        let sizing_bytes = super::workspace_size::checked_workspace_size(
            0,
            &[
                size_of::<Result<usize, crate::ProjectionError>>(),
                size_of::<Result<u64, crate::ProjectionError>>(),
                size_of::<u64>(),
            ],
        )
        .map_err(record_located)?;
        let construction_bytes = super::workspace_size::checked_workspace_size(
            builder_bytes.max(handoff_bytes).max(sizing_bytes),
            &[
                size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>(),
                size_of::<Result<ScratchGrant<'account>, Located>>(),
                size_of::<ScratchGrant<'account>>(),
                size_of::<usize>(),
                size_of::<usize>(),
            ],
        )
        .map_err(record_located)?;
        let invocation_bytes = super::workspace_size::checked_workspace_size(
            0,
            &[
                size_of::<State>(),
                size_of::<State>(),
                size_of::<fn(State) -> Producer>(),
                size_of::<usize>(),
                size_of::<usize>(),
                size_of::<Option<ScopedSourceScratchReceipt<'account>>>(),
                size_of::<Result<Result<Projection, Infallible>, Located>>(),
                size_of::<Result<Projection, Located>>(),
                size_of::<Result<Projection, Located>>(),
            ],
        )
        .map_err(record_located)?;
        Ok((construction_bytes, invocation_bytes))
    }

    /// Bytes of the largest pair of builder states that are live at once while the preparation is built.
    fn builder_bytes() -> Result<u64, Located> {
        let pair = |first, second| {
            super::workspace_size::checked_workspace_size(0, &[first, second])
                .map_err(record_located)
        };
        let largest = pair(
            size_of::<RootProjectionPreparationBuilder<'context, 'account, State, Producer>>(),
            size_of::<
                RootProjectionPreparationBuilder<'context, 'account, State, Producer, ContextSet>,
            >(),
        )?
        .max(pair(
            size_of::<
                RootProjectionPreparationBuilder<'context, 'account, State, Producer, ContextSet>,
            >(),
            size_of::<
                RootProjectionPreparationBuilder<
                    'context,
                    'account,
                    State,
                    Producer,
                    ConstructionSet,
                >,
            >(),
        )?)
        .max(pair(
            size_of::<
                RootProjectionPreparationBuilder<
                    'context,
                    'account,
                    State,
                    Producer,
                    ConstructionSet,
                >,
            >(),
            size_of::<
                RootProjectionPreparationBuilder<'context, 'account, State, Producer, FrameSet>,
            >(),
        )?)
        .max(pair(
            size_of::<
                RootProjectionPreparationBuilder<'context, 'account, State, Producer, FrameSet>,
            >(),
            size_of::<
                RootProjectionPreparationBuilder<'context, 'account, State, Producer, ScopeSet>,
            >(),
        )?)
        .max(pair(
            size_of::<
                RootProjectionPreparationBuilder<'context, 'account, State, Producer, ScopeSet>,
            >(),
            size_of::<Self>(),
        )?);
        Ok(largest)
    }

    pub(in crate::source) fn project(
        mut self,
        state: State,
        constructor: fn(State) -> Producer,
        delivery_bytes: usize,
        return_reservation: Option<ScopedSourceScratchReceipt<'account>>,
    ) -> Result<Projection, Located> {
        if self.finish_construction()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let Self {
            context,
            frame,
            scope,
            ..
        } = self;
        let outcome =
            match try_root_protocol_from_state_in(context, state, constructor, delivery_bytes) {
                Err(located) => Err(located),
                Ok(Err(never)) => match never {},
                Ok(Ok(projected)) => Ok(projected),
            };
        drop(return_reservation);
        drop(frame);
        let checkpoint = crate::traversal::projection_checkpoint_located();
        drop(scope);
        match outcome {
            Err(located) => Err(located),
            Ok(projected) => match checkpoint? {
                ControlFlow::Continue(()) => Ok(projected),
                ControlFlow::Break(()) => Ok(Projection::Stopped),
            },
        }
    }

    pub(in crate::source) fn finish_construction(&mut self) -> Result<ControlFlow<()>, Located> {
        let before = crate::traversal::projection_checkpoint_located();
        drop(self.construction.take());
        match before {
            Ok(ControlFlow::Continue(())) => crate::traversal::projection_checkpoint_located(),
            other => other,
        }
    }
}
