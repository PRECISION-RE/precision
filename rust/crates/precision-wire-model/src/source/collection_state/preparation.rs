use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use super::{CollectionState, operation::admitted_collection};
use crate::{
    CollectionSourceError, Projection, ProjectionError, ScratchGrant, ScratchRefusal,
    SourceContext, projection_checkpoint,
};

/// The builder once the context is set, then each later member of it in turn.
type ContextSet = collection_preparation_builder::SetContext;
type ConstructionSet = collection_preparation_builder::SetConstruction<ContextSet>;
type FrameSet = collection_preparation_builder::SetGrant<ConstructionSet>;
type ScopeSet = collection_preparation_builder::SetScope<FrameSet>;

/// Original-account preparation for one explicit collection producer.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(in crate::source) struct CollectionPreparation<
    'context,
    'account,
    State,
    Producer,
    E: Error + 'static,
> {
    pub(super) context: &'context SourceContext<'account>,
    construction: Option<ScratchGrant<'account>>,
    #[builder(name = grant)]
    _grant: ScratchGrant<'account>,
    #[builder(name = scope)]
    _scope: crate::traversal::root_scope::RootScope,
    #[builder(skip = PhantomData)]
    marker: PhantomData<fn(State) -> (Producer, E)>,
}

impl<'context, 'account, State, Producer, E: Error + 'static>
    CollectionPreparation<'context, 'account, State, Producer, E>
{
    pub(in crate::source) fn new(
        context: &'context SourceContext<'account>,
    ) -> Result<ControlFlow<(), Self>, CollectionSourceError<E>> {
        if projection_checkpoint()
            .map_err(CollectionSourceError::Producer)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let scope = crate::traversal::root_scope::RootScope::enter();
        let builder_bytes = Self::builder_bytes();
        let (construction_bytes, invocation_bytes) = Self::frame_bytes(builder_bytes);
        let construction = context
            .reserve(1, u64::try_from(construction_bytes).unwrap_or(u64::MAX))
            .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
        if projection_checkpoint()
            .map_err(CollectionSourceError::Producer)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let construction = construction.map_err(CollectionSourceError::Producer)?;
        let grant = context
            .reserve(1, u64::try_from(invocation_bytes).unwrap_or(u64::MAX))
            .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
        if projection_checkpoint()
            .map_err(CollectionSourceError::Producer)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let preparation = Self::builder()
            .context(context)
            .construction(construction)
            .grant(grant.map_err(CollectionSourceError::Producer)?)
            .scope(scope)
            .build();
        Ok(ControlFlow::Continue(preparation))
    }

    /// Bytes of the construction frame, then of the invocation frame, once the builder states are sized.
    fn frame_bytes(builder_bytes: usize) -> (usize, usize) {
        let handoff_bytes = size_of::<Self>()
            .saturating_add(size_of::<Option<ScratchGrant<'account>>>())
            .saturating_add(size_of::<Option<ScratchGrant<'account>>>())
            .saturating_add(size_of::<Result<ControlFlow<()>, CollectionSourceError<E>>>())
            .saturating_add(size_of::<Result<ControlFlow<()>, CollectionSourceError<E>>>());
        let construction_bytes = builder_bytes
            .max(handoff_bytes)
            .saturating_add(size_of::<
                Result<ControlFlow<(), Self>, CollectionSourceError<E>>,
            >())
            .saturating_add(size_of::<
                Result<ControlFlow<(), Self>, CollectionSourceError<E>>,
            >())
            .saturating_add(size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>())
            .saturating_add(size_of::<
                Result<ScratchGrant<'account>, crate::traversal::root_scope::Located>,
            >())
            .saturating_add(size_of::<ScratchGrant<'account>>())
            .saturating_add(size_of::<usize>())
            .saturating_add(size_of::<usize>());
        let invocation_bytes = size_of::<State>()
            .saturating_add(size_of::<State>())
            .saturating_add(size_of::<fn(State) -> Producer>())
            .saturating_add(size_of::<usize>())
            .saturating_add(size_of::<Option<&crate::TypedFailureCapture>>())
            .saturating_add(size_of::<Result<Projection, CollectionSourceError<E>>>());
        (construction_bytes, invocation_bytes)
    }

    /// Bytes of the largest pair of builder states that are live at once while the preparation is built.
    fn builder_bytes() -> usize {
        size_of::<CollectionPreparationBuilder<'context, 'account, State, Producer, E>>()
            .saturating_add(size_of::<
                CollectionPreparationBuilder<'context, 'account, State, Producer, E, ContextSet>,
            >())
            .max(
                size_of::<
                    CollectionPreparationBuilder<
                        'context,
                        'account,
                        State,
                        Producer,
                        E,
                        ContextSet,
                    >,
                >()
                .saturating_add(size_of::<
                    CollectionPreparationBuilder<
                        'context,
                        'account,
                        State,
                        Producer,
                        E,
                        ConstructionSet,
                    >,
                >()),
            )
            .max(
                size_of::<
                    CollectionPreparationBuilder<
                        'context,
                        'account,
                        State,
                        Producer,
                        E,
                        ConstructionSet,
                    >,
                >()
                .saturating_add(size_of::<
                    CollectionPreparationBuilder<'context, 'account, State, Producer, E, FrameSet>,
                >()),
            )
            .max(
                size_of::<
                    CollectionPreparationBuilder<'context, 'account, State, Producer, E, FrameSet>,
                >()
                .saturating_add(size_of::<
                    CollectionPreparationBuilder<'context, 'account, State, Producer, E, ScopeSet>,
                >()),
            )
            .max(
                size_of::<
                    CollectionPreparationBuilder<'context, 'account, State, Producer, E, ScopeSet>,
                >()
                .saturating_add(size_of::<Self>()),
            )
    }

    pub(in crate::source) fn visit<Consumer: ?Sized>(
        mut self,
        visitor: &mut Consumer,
        consumer: ScratchGrant<'account>,
        state: State,
        constructor: fn(State) -> Producer,
        producer_additional_bytes: usize,
        capture: Option<&crate::TypedFailureCapture>,
    ) -> Result<Projection, CollectionSourceError<E>>
    where
        Producer: FnOnce(
            &mut CollectionState<'_, E>,
            &mut Consumer,
            ScratchGrant<'account>,
        ) -> Result<ControlFlow<()>, ProjectionError>,
    {
        if self.finish_construction()?.is_break() {
            return Ok(Projection::Stopped);
        }
        admitted_collection(
            self,
            visitor,
            consumer,
            state,
            constructor,
            producer_additional_bytes,
            capture,
        )
    }

    pub(in crate::source) fn finish_construction(
        &mut self,
    ) -> Result<ControlFlow<()>, CollectionSourceError<E>> {
        let before = projection_checkpoint().map_err(CollectionSourceError::Producer);
        drop(self.construction.take());
        match before {
            Ok(ControlFlow::Continue(())) => {
                projection_checkpoint().map_err(CollectionSourceError::Producer)
            }
            other => other,
        }
    }
}
