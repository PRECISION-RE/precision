use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use super::{CollectionState, consumer};
use crate::source::{SourceNode, SourceValue};
use crate::traversal::protocol_slot::ProtocolSlot;
use crate::traversal::root_scope::{Located, RootScope};
use crate::{
    Projection, ProjectionError, ScratchGrant, ScratchRefusal, SourceContext, projection_checkpoint,
};

/// Admission before one collection child callback is constructed.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(in crate::source) struct CollectionChildPreparation<'context, 'account, State, Callback> {
    context: &'context SourceContext<'account>,
    #[builder(name = grant)]
    _grant: ScratchGrant<'account>,
    #[builder(name = scope)]
    _scope: RootScope,
    #[builder(skip = PhantomData)]
    marker: PhantomData<fn(State) -> Callback>,
}

impl<'context, 'account, State, Callback>
    CollectionChildPreparation<'context, 'account, State, Callback>
{
    pub(in crate::source) fn new(
        context: &'context SourceContext<'account>,
    ) -> Result<ControlFlow<(), Self>, ProjectionError> {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let scope = RootScope::enter();
        let builder_bytes = Self::builder_bytes();
        let bytes = builder_bytes
            .saturating_add(size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>())
            .saturating_add(size_of::<
                Result<ControlFlow<(), ScratchGrant<'account>>, Located>,
            >())
            .saturating_add(size_of::<
                Result<ControlFlow<(), ScratchGrant<'account>>, Located>,
            >())
            .saturating_add(size_of::<Result<ScratchGrant<'account>, Located>>())
            .saturating_add(size_of::<ScratchGrant<'account>>())
            .saturating_add(size_of::<ScratchGrant<'account>>())
            .saturating_add(size_of::<State>())
            .saturating_add(size_of::<State>())
            .saturating_add(size_of::<fn(State) -> Callback>());
        let grant = context
            .reserve(1, u64::try_from(bytes).unwrap_or(u64::MAX))
            .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let preparation = Self::builder()
            .context(context)
            .grant(grant?)
            .scope(scope)
            .build();
        Ok(ControlFlow::Continue(preparation))
    }

    /// Bytes of the largest pair of builder states that are live at once while the preparation is built.
    fn builder_bytes() -> usize {
        size_of::<CollectionChildPreparationBuilder<'context, 'account, State, Callback>>()
            .saturating_add(size_of::<
                CollectionChildPreparationBuilder<
                    'context,
                    'account,
                    State,
                    Callback,
                    collection_child_preparation_builder::SetContext,
                >,
            >())
            .max(
                size_of::<
                    CollectionChildPreparationBuilder<
                        'context,
                        'account,
                        State,
                        Callback,
                        collection_child_preparation_builder::SetContext,
                    >,
                >()
                .saturating_add(size_of::<
                    CollectionChildPreparationBuilder<
                        'context,
                        'account,
                        State,
                        Callback,
                        collection_child_preparation_builder::SetGrant<
                            collection_child_preparation_builder::SetContext,
                        >,
                    >,
                >()),
            )
            .max(
                size_of::<
                    CollectionChildPreparationBuilder<
                        'context,
                        'account,
                        State,
                        Callback,
                        collection_child_preparation_builder::SetGrant<
                            collection_child_preparation_builder::SetContext,
                        >,
                    >,
                >()
                .saturating_add(size_of::<
                    CollectionChildPreparationBuilder<
                        'context,
                        'account,
                        State,
                        Callback,
                        collection_child_preparation_builder::SetScope<
                            collection_child_preparation_builder::SetGrant<
                                collection_child_preparation_builder::SetContext,
                            >,
                        >,
                    >,
                >()),
            )
            .max(
                size_of::<
                    CollectionChildPreparationBuilder<
                        'context,
                        'account,
                        State,
                        Callback,
                        collection_child_preparation_builder::SetScope<
                            collection_child_preparation_builder::SetGrant<
                                collection_child_preparation_builder::SetContext,
                            >,
                        >,
                    >,
                >()
                .saturating_add(size_of::<Self>()),
            )
    }

    pub(in crate::source) fn visit<E: Error + 'static>(
        self,
        collection: &mut CollectionState<'_, E>,
        element: &dyn SourceValue,
        state: State,
        constructor: fn(State) -> Callback,
    ) -> ControlFlow<()>
    where
        Callback: FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E>,
    {
        let context = self.context;
        let result = crate::traversal::protocol_slot_transfer::admit_handoff::<Callback>(context)
            .map_err(|located| located.cause);
        let handoff = match result {
            Ok(ControlFlow::Continue(handoff)) => handoff,
            Ok(ControlFlow::Break(())) => {
                return collection.complete_visit(Ok(Projection::Stopped));
            }
            Err(source) => return collection.complete_visit(Err(source)),
        };
        let result =
            ProtocolSlot::new_checked_in_from_state_transfer(context, 0, state, constructor)
                .map_err(|located| located.cause);
        let mut callback = match result {
            Ok(ControlFlow::Continue(callback)) => callback,
            Ok(ControlFlow::Break(())) => {
                return collection.complete_visit(Ok(Projection::Stopped));
            }
            Err(source) => return collection.complete_visit(Err(source)),
        };
        match callback
            .finish_construction()
            .map_err(|located| located.cause)
        {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => {
                return collection.complete_visit(Ok(Projection::Stopped));
            }
            Err(source) => return collection.complete_visit(Err(source)),
        }
        drop(handoff);
        match projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => {
                return collection.complete_visit(Ok(Projection::Stopped));
            }
            Err(source) => return collection.complete_visit(Err(source)),
        }
        drop(self);
        match projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => {
                return collection.complete_visit(Ok(Projection::Stopped));
            }
            Err(source) => return collection.complete_visit(Err(source)),
        }
        let projected =
            consumer::project_prepared_in(context, collection, element, &mut callback.resident);
        drop(callback.resident);
        let checkpoint = projection_checkpoint();
        drop(callback.scope);
        let projected = match projected {
            Err(source) => Err(source),
            Ok(projection) => match checkpoint {
                Err(source) => Err(source),
                Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
                Ok(ControlFlow::Continue(())) => Ok(projection),
            },
        };
        collection.complete_visit(projected)
    }
}

/// Caller storage for one child preparation attempt and handoff.
pub(in crate::source) fn bootstrap_bytes<
    'context,
    'account: 'context,
    State,
    Callback,
    Constructor,
>(
    _: Constructor,
) -> Result<usize, ProjectionError>
where
    Constructor: FnOnce(State) -> Callback,
{
    type Preparation<'context, 'account, State, Callback> =
        CollectionChildPreparation<'context, 'account, State, Callback>;
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<Constructor>(),
            size_of::<
                Result<
                    ControlFlow<(), Preparation<'context, 'account, State, Callback>>,
                    ProjectionError,
                >,
            >(),
            size_of::<
                Result<
                    ControlFlow<(), Preparation<'context, 'account, State, Callback>>,
                    ProjectionError,
                >,
            >(),
            size_of::<Result<ScratchGrant<'account>, ScratchRefusal>>(),
            size_of::<ScratchGrant<'account>>(),
            size_of::<&'context SourceContext<'account>>(),
            size_of::<usize>(),
            size_of::<usize>(),
        ],
    )?;
    usize::try_from(bytes).map_err(|_| ProjectionError::WorkspaceSizeOverflow)
}
