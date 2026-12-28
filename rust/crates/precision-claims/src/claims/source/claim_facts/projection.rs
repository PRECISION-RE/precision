use std::{error::Error, ops::ControlFlow};

use precision_wire_model::{
    DirectModelVisit, ModelVisitBootstrap, ModelVisitError, ModelVisitReporter, Projection,
    ProjectionError, ScratchGrant, ScratchRefusal, SourceContext, SourceModel, SourceNode,
    TypedFailureBoundaryError, TypedFailureCapture,
};

use crate::{Claim, ClaimSourceFactsError, ClaimSourceFactsVisitor};

use super::super::error::ContentProjectionError;
use super::{checkpoint, select_failure};

type VisitError<V> = ModelVisitError<<Claim as SourceModel>::Error, ClaimSourceFactsError<V>>;
type VisitResult<V> = Result<Projection, VisitError<V>>;
type FactsResult<V> = Result<Projection, ClaimSourceFactsError<V>>;
type PreparedVisit<'call, 'account, 'source, V> = ModelVisitBootstrap<
    'call,
    'account,
    Claim,
    ClaimSourceFactsError<V>,
    SourceNode<'source>,
    DirectModelVisit,
>;

enum Delivery<'call, 'account, 'source, 'visitor, V: Error + 'static> {
    Pending {
        context: &'call SourceContext<'account>,
        source: SourceNode<'source>,
        visitor: &'call mut ClaimSourceFactsVisitor<'visitor, V>,
    },
    Returned(FactsResult<V>),
}

pub(super) fn return_bytes<V: Error + 'static>() -> Result<u64, ProjectionError> {
    const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<VisitResult<V>>(),
                size_of::<Delivery<'_, '_, '_, '_, V>>(),
                size_of::<ScratchGrant<'_>>(),
            ],
        )
    }
}

#[expect(
    clippy::unreachable,
    reason = "the facts visit delivers once, then transfers its result"
)]
pub(super) fn run<V: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    visitor: &mut ClaimSourceFactsVisitor<'_, V>,
    frame: ScratchGrant<'_>,
) -> FactsResult<V> {
    let mut delivery = Delivery::Pending {
        context,
        source,
        visitor,
    };
    let projected = match prepare::<V>(context) {
        Ok(ControlFlow::Continue(bootstrap)) => {
            precision_wire_model::try_project_model_source_with_reporting::<
                Claim,
                ClaimSourceFactsError<V>,
            >(
                bootstrap,
                source,
                &mut |wire, reporter: &mut ModelVisitReporter<'_, ClaimSourceFactsError<V>>| {
                    let Delivery::Pending {
                        context,
                        source,
                        visitor,
                    } = &mut delivery
                    else {
                        unreachable!("completed facts visit delivered a value");
                    };
                    super::event::deliver(context, *source, visitor, wire, |source| {
                        reporter.report(source)
                    })
                },
            )
            .map_err(map_visit_error)
        }
        Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
        Err(source) => Err(source),
    };
    delivery = Delivery::Returned(projected);
    let Delivery::Returned(outcome) = delivery else {
        unreachable!("facts visit did not transfer its result");
    };
    precision_wire_model::with_typed_failure_scope(|capture| finish(capture, outcome, frame))
        .map_err(unwrap_boundary)
}

fn prepare<'call, 'account, 'source, V: Error + 'static>(
    context: &'call SourceContext<'account>,
) -> Result<ControlFlow<(), PreparedVisit<'call, 'account, 'source, V>>, ClaimSourceFactsError<V>> {
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<TypedFailureCapture>(),
                size_of::<Result<u64, ProjectionError>>(),
                size_of::<u64>(),
                size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<
                    Result<ControlFlow<(), PreparedVisit<'_, '_, '_, V>>, ClaimSourceFactsError<V>>,
                >(),
                size_of::<&SourceContext<'_>>(),
            ],
        )
    }
    .map_err(ContentProjectionError::from)?;
    let setup = context.reserve(1, bytes);
    if checkpoint::<V>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let setup = setup.map_err(ContentProjectionError::from)?;
    precision_wire_model::with_typed_failure_scope(|capture| {
        let selected = prepare_visit::<V>(context, capture);
        drop(setup);
        if selected.is_ok() && checkpoint::<V>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        selected
    })
    .map_err(unwrap_boundary)
}

fn prepare_visit<'call, 'account, 'source, V: Error + 'static>(
    context: &'call SourceContext<'account>,
    capture: &TypedFailureCapture,
) -> Result<ControlFlow<(), PreparedVisit<'call, 'account, 'source, V>>, ClaimSourceFactsError<V>> {
    let bytes =
        precision_wire_model::direct_model_visit_factory_bytes::<Claim, ClaimSourceFactsError<V>>()
            .map_err(|source| ClaimSourceFactsError::Model(source.into()))?;
    let factory = context.reserve(1, bytes);
    if checkpoint::<V>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let factory = match factory {
        Ok(factory) => factory,
        Err(source) => {
            return select_failure(capture, ContentProjectionError::from(source).into())
                .map(|_| ControlFlow::Break(()));
        }
    };
    let prepared =
        match precision_wire_model::prepare_direct_model_visit::<Claim, ClaimSourceFactsError<V>>(
            context,
        ) {
            Ok(prepared) => Ok(prepared),
            Err(source) => {
                select_failure(capture, map_visit_error(source)).map(|_| ControlFlow::Break(()))
            }
        };
    drop(factory);
    prepared
}

fn finish<V: Error + 'static>(
    capture: &TypedFailureCapture,
    outcome: FactsResult<V>,
    frame: ScratchGrant<'_>,
) -> FactsResult<V> {
    let outcome = match outcome {
        Ok(projected) => Ok(projected),
        Err(source) => select_failure(capture, source).map(|_| Projection::Stopped),
    };
    drop(frame);
    if outcome.is_ok() && checkpoint::<V>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    outcome
}

fn map_visit_error<V: Error + 'static>(source: VisitError<V>) -> ClaimSourceFactsError<V> {
    match source {
        ModelVisitError::Model(source) => ClaimSourceFactsError::Model(source),
        ModelVisitError::Visitor { source } => source,
    }
}

fn unwrap_boundary<V: Error + 'static>(
    error: TypedFailureBoundaryError<ClaimSourceFactsError<V>>,
) -> ClaimSourceFactsError<V> {
    match error {
        TypedFailureBoundaryError::Operation(source) => source,
        TypedFailureBoundaryError::Unreported => {
            ContentProjectionError::from(ProjectionError::UnreportedTypedFailure).into()
        }
    }
}
