use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use super::{SourceOccurrence, SourceSequence, admit_indexed_invocation};
use crate::{ObjectModelError, Projection, ScratchGrant, SourceContext, TypedFailureCapture};

/// Original-account ownership for one indexed element invocation and result handoff.
pub struct IndexedElementPreparation<'scope, 'account, 'source, State, Domain: Error + 'static> {
    context: &'scope SourceContext<'account>,
    capture: &'scope TypedFailureCapture,
    _grant: ScratchGrant<'account>,
    _marker: PhantomData<fn(&mut State, SourceOccurrence<'source>) -> Domain>,
}

impl<State, Domain: Error + 'static> std::fmt::Debug
    for IndexedElementPreparation<'_, '_, '_, State, Domain>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("IndexedElementPreparation")
            .finish_non_exhaustive()
    }
}

impl<'scope, 'account, 'source, State, Domain: Error + 'static>
    IndexedElementPreparation<'scope, 'account, 'source, State, Domain>
{
    /// Validates one element stream with synchronous, original-account workspace.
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
        sequence: &'source SourceSequence<'source>,
        mut state: State,
        visitor: fn(&mut State, SourceOccurrence<'source>) -> Result<ControlFlow<()>, Domain>,
        finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
        failure: fn(&mut State, ObjectModelError<Domain>),
        fallback_failure: fn(crate::ProjectionError) -> ObjectModelError<Domain>,
    ) -> Result<Projection, ObjectModelError<Domain>> {
        let projection =
            |source| ObjectModelError::Members(crate::CollectionSourceError::Producer(source));
        match context.local_source_checkpoint().map_err(projection)? {
            Some(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            None => {
                let ControlFlow::Continue(preparation) = Self::new(context, capture)? else {
                    return Ok(Projection::Stopped);
                };
                return preparation
                    .visit(sequence, state, visitor, finish, failure)
                    .map_err(fallback_failure);
            }
            Some(ControlFlow::Continue(())) => {}
        }
        let occurrence_bytes = size_of::<(crate::SourcePosition, SourceOccurrence<'source>)>();
        super::preparation::visit_locally(
            context,
            capture,
            &mut state,
            occurrence_bytes,
            |delivery, state| {
                sequence
                    .provider()
                    .visit_element_positions(&mut |position| {
                        delivery.deliver(state, |indexed, state| {
                            indexed.visit_element_state(
                                state,
                                visitor,
                                SourceOccurrence::at(sequence, position),
                            )
                        })
                    })
            },
            finish,
            failure,
        )
    }

    /// Admits the concrete state, invocation and result carriers before construction.
    ///
    /// # Errors
    /// Original account or pending protocol refusal.
    pub fn new(
        context: &'scope SourceContext<'account>,
        capture: &'scope TypedFailureCapture,
    ) -> Result<ControlFlow<(), Self>, ObjectModelError<Domain>> {
        let arguments = size_of::<&SourceSequence<'source>>()
            .saturating_add(size_of::<&SourceSequence<'source>>())
            .saturating_add(size_of::<
                fn(&mut State, SourceOccurrence<'source>) -> Result<ControlFlow<()>, Domain>,
            >())
            .saturating_add(size_of::<
                fn(&mut State, SourceOccurrence<'source>) -> Result<ControlFlow<()>, Domain>,
            >());
        let bytes = super::preparation::preparation_bytes::<Self, State, Domain>(arguments);
        let ControlFlow::Continue(grant) =
            admit_indexed_invocation::<Domain>(context, capture, bytes)?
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
        sequence: &'source SourceSequence<'source>,
        mut state: State,
        visitor: fn(&mut State, SourceOccurrence<'source>) -> Result<ControlFlow<()>, Domain>,
        finish: fn(&mut State) -> Result<Projection, ObjectModelError<Domain>>,
        failure: fn(&mut State, ObjectModelError<Domain>),
    ) -> Result<Projection, crate::ProjectionError> {
        let outcome = super::visit_source_element_identities_with_state_in(
            self.context,
            self.capture,
            sequence,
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
