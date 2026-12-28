use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use super::{SourceObject, SourceOccurrence, admit_indexed_invocation_raw};
use crate::{
    ObjectModelError, Projection, ScratchGrant, SourceContext, TypedFailureCapture, WireText,
};

enum MemberInvocationError {
    Producer(crate::ProjectionError),
    Release(crate::ProjectionError),
}
impl MemberInvocationError {
    fn source(self) -> crate::ProjectionError {
        match self {
            Self::Producer(source) | Self::Release(source) => source,
        }
    }
}

/// Original-account ownership for one indexed member invocation and result handoff.
pub struct IndexedMemberPreparation<'scope, 'account, 'source, State, Domain: Error + 'static> {
    context: &'scope SourceContext<'account>,
    capture: &'scope TypedFailureCapture,
    _grant: ScratchGrant<'account>,
    _marker: PhantomData<fn(&mut State, SourceOccurrence<'source>) -> Domain>,
}

impl<State, Domain: Error + 'static> std::fmt::Debug
    for IndexedMemberPreparation<'_, '_, '_, State, Domain>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("IndexedMemberPreparation")
            .finish_non_exhaustive()
    }
}

impl<'scope, 'account, 'source, State, Domain: Error + 'static>
    IndexedMemberPreparation<'scope, 'account, 'source, State, Domain>
{
    /// Validates one member stream with synchronous, original-account workspace.
    /// The caller owns the state construction, callback and receiving slots.
    ///
    /// # Errors
    /// Original admission or indexed projection refusal.
    #[expect(
        clippy::too_many_arguments,
        reason = "each carrier is passed by position and charged by its own type"
    )]
    pub fn visit_locally(
        context: &'scope SourceContext<'account>,
        capture: &'scope TypedFailureCapture,
        object: &'source SourceObject<'source>,
        state: State,
        visitor: for<'text> fn(
            &mut State,
            WireText<'text>,
            SourceOccurrence<'source>,
        ) -> Result<ControlFlow<()>, Domain>,
        finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
        failure: fn(&mut State, ObjectModelError<Domain>),
        fallback_failure: fn(crate::ProjectionError) -> ObjectModelError<Domain>,
    ) -> Result<Projection, ObjectModelError<Domain>> {
        Self::invoke(context, capture, object, state, visitor, finish, failure).map_err(|source| {
            match source {
                MemberInvocationError::Producer(source) => {
                    ObjectModelError::Members(crate::CollectionSourceError::Producer(source))
                }
                MemberInvocationError::Release(source) => fallback_failure(source),
            }
        })
    }

    /// Visits members with the original typed destination and a narrow provider result.
    /// The caller checks the failure destination before consuming this result.
    ///
    /// # Errors
    /// Original provider admission or replay protocol failure.
    #[doc(hidden)]
    pub fn visit_with_projected_failure(
        context: &'scope SourceContext<'account>,
        capture: &'scope TypedFailureCapture,
        object: &'source SourceObject<'source>,
        state: State,
        visitor: for<'text> fn(
            &mut State,
            WireText<'text>,
            SourceOccurrence<'source>,
        ) -> Result<ControlFlow<()>, Domain>,
        finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
        failure: fn(&mut State, ObjectModelError<Domain>),
    ) -> Result<Projection, crate::ProjectionError> {
        Self::invoke(context, capture, object, state, visitor, finish, failure)
            .map_err(MemberInvocationError::source)
    }

    fn invoke(
        context: &'scope SourceContext<'account>,
        capture: &'scope TypedFailureCapture,
        object: &'source SourceObject<'source>,
        mut state: State,
        visitor: for<'text> fn(
            &mut State,
            WireText<'text>,
            SourceOccurrence<'source>,
        ) -> Result<ControlFlow<()>, Domain>,
        finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
        failure: fn(&mut State, ObjectModelError<Domain>),
    ) -> Result<Projection, MemberInvocationError> {
        let producer = MemberInvocationError::Producer;
        match context.local_source_checkpoint().map_err(producer)? {
            Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            None => {
                let ControlFlow::Continue(preparation) =
                    Self::prepare(context, capture).map_err(producer)?
                else {
                    return Ok(Projection::Stopped);
                };
                return preparation
                    .visit(object, state, visitor, finish, failure)
                    .map_err(MemberInvocationError::Release);
            }
            Some(ControlFlow::Continue(())) => {}
        }
        let occurrence_bytes = size_of::<(
            WireText<'_>,
            crate::SourcePosition,
            SourceOccurrence<'source>,
        )>();
        super::preparation::visit_locally_projected(
            context,
            capture,
            &mut state,
            occurrence_bytes,
            |delivery, state| {
                object
                    .provider()
                    .visit_member_positions(&mut |name, position| {
                        delivery.deliver(state, |indexed, state| {
                            indexed.visit_member_state(
                                state,
                                visitor,
                                name,
                                SourceOccurrence::at(object, position),
                            )
                        })
                    })
            },
            finish,
            failure,
        )
        .map_err(producer)
    }

    /// Admits the concrete state, invocation and result carriers before construction.
    ///
    /// # Errors
    /// Original account or pending protocol refusal.
    pub fn new(
        context: &'scope SourceContext<'account>,
        capture: &'scope TypedFailureCapture,
    ) -> Result<ControlFlow<(), Self>, ObjectModelError<Domain>> {
        Self::prepare(context, capture).map_err(|source| {
            ObjectModelError::Members(crate::CollectionSourceError::Producer(source))
        })
    }

    fn prepare(
        context: &'scope SourceContext<'account>,
        capture: &'scope TypedFailureCapture,
    ) -> Result<ControlFlow<(), Self>, crate::ProjectionError> {
        let arguments = size_of::<&SourceObject<'source>>()
            .saturating_add(size_of::<&SourceObject<'source>>())
            .saturating_add(size_of::<
                for<'text> fn(
                    &mut State,
                    WireText<'text>,
                    SourceOccurrence<'source>,
                ) -> Result<ControlFlow<()>, Domain>,
            >())
            .saturating_add(size_of::<
                for<'text> fn(
                    &mut State,
                    WireText<'text>,
                    SourceOccurrence<'source>,
                ) -> Result<ControlFlow<()>, Domain>,
            >());
        let bytes = super::preparation::preparation_bytes::<Self, State, Domain>(arguments);
        let ControlFlow::Continue(grant) = admit_indexed_invocation_raw(context, capture, bytes)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(Self {
            context,
            capture,
            _grant: grant,
            _marker: PhantomData,
        }))
    }

    /// Delivers a selected failure before releasing its result owner.
    ///
    /// # Errors
    /// Original protocol failure observed during release.
    pub fn visit(
        self,
        object: &'source SourceObject<'source>,
        mut state: State,
        visitor: for<'text> fn(
            &mut State,
            WireText<'text>,
            SourceOccurrence<'source>,
        ) -> Result<ControlFlow<()>, Domain>,
        finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
        failure: fn(&mut State, ObjectModelError<Domain>),
    ) -> Result<Projection, crate::ProjectionError> {
        let outcome = super::visit_source_member_identities_with_state_in(
            self.context,
            self.capture,
            object,
            &mut state,
            visitor,
        );
        let result = super::preparation::finish_invocation(
            self.capture,
            &mut state,
            outcome,
            finish,
            failure,
        );
        drop(state);
        drop(self);
        match crate::projection_checkpoint()? {
            ControlFlow::Continue(()) => Ok(result),
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        }
    }
}
