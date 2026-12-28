use std::{convert::Infallible, error::Error, ops::ControlFlow};

use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    LocalModelAction, ModelOperation, ModelProjectionError, ModelVisitError, Projection,
    ProjectionError, SourceConstruction, SourceContext, SourceModel, SourceNode, SourceValue,
    SourceVisitor, WireValue,
};

use super::super::{
    charged_pass::ChargedPass, checked_source_checkpoint::CheckedSourceCheckpoint,
    source_cursor::SourceCursor,
};
use super::SourceTraversal;
use crate::codec::{ModelSourceError, SourceError};

/// A model visit returned its cause through the caller's admitted slot.
#[derive(Debug, thiserror::Error)]
#[error("model visit refused")]
pub(super) struct ReportedModelFailure;

pub(super) fn save_failure<E>(selected: &mut Option<E>, source: E) -> ReportedModelFailure {
    *selected = Some(source);
    ReportedModelFailure
}

pub(super) fn report_new<
    A: Error + 'static,
    D: Error + 'static,
    V: Error + 'static,
    C: Error + 'static,
>(
    capture: &precision_wire_model::TypedFailureCapture,
    selected: &mut Option<ModelSourceError<A, D, V, C>>,
    source: ModelSourceError<A, D, V, C>,
) -> Result<Projection, ReportedModelFailure> {
    select_new(capture, selected, source).map(|projected| projected.unwrap_or(Projection::Stopped))
}

/// Transfers the stop to the enclosing capture while leaving its cause in the original slot.
pub(super) fn transfer_failure<
    A: Error + 'static,
    D: Error + 'static,
    V: Error + 'static,
    C: Error + 'static,
>(
    capture: &precision_wire_model::TypedFailureCapture,
    selected: &mut Option<ModelSourceError<A, D, V, C>>,
) -> Result<Projection, ReportedModelFailure> {
    if capture.owns_stop() {
        *selected = None;
        return Ok(Projection::Stopped);
    }
    match capture.capture() {
        Ok(true) => Err(ReportedModelFailure),
        Ok(false) => {
            *selected = None;
            Ok(Projection::Stopped)
        }
        Err(prior) => {
            drop(selected.take());
            *selected = Some(ModelSourceError::from(ModelProjectionError::<D>::from(
                prior,
            )));
            Err(ReportedModelFailure)
        }
    }
}

pub(super) trait DirectReplay<T: SourceModel, V: Error + 'static> {
    const DELIVERS_VALUE: bool = true;

    fn project(
        &mut self,
        context: &SourceContext<'_>,
        source: SourceNode<'_>,
        consumer: &mut ModelConsumer<'_, V>,
    ) -> Result<Projection, ModelVisitError<T::Error, V>>;

    fn project_source_value<S: SourceValue + ?Sized>(
        &mut self,
        _: &SourceContext<'_>,
        _: &S,
    ) -> Option<Result<Projection, ModelVisitError<T::Error, V>>> {
        None
    }
}

pub(super) struct UseSourceModel;

impl<T: SourceModel, V: Error + 'static> DirectReplay<T, V> for UseSourceModel {
    fn project(
        &mut self,
        context: &SourceContext<'_>,
        source: SourceNode<'_>,
        consumer: &mut ModelConsumer<'_, V>,
    ) -> Result<Projection, ModelVisitError<T::Error, V>> {
        precision_wire_model::try_project_local_model_source::<T, V>(context, source, consumer)
    }
}

pub(super) struct UseLocalAction<'call, 'action, Domain>(
    pub(super) &'call mut LocalModelAction<'action, Domain>,
);

impl<T: SourceModel, V: Error + 'static> DirectReplay<T, V> for UseLocalAction<'_, '_, T::Error> {
    fn project(
        &mut self,
        context: &SourceContext<'_>,
        source: SourceNode<'_>,
        consumer: &mut ModelConsumer<'_, V>,
    ) -> Result<Projection, ModelVisitError<T::Error, V>> {
        precision_wire_model::try_project_local_model_action::<T, V>(
            context, source, self.0, consumer,
        )
    }
}

/// Consumer of a projected model value.
type ModelConsumer<'consume, V> =
    dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, V> + 'consume;

/// Where an admission refusal of the replay is selected, and the source offset it is reported at.
type AdmissionSelection<'call, 'capture, Admission, Domain, Visitor, Checkpoint> = (
    &'capture precision_wire_model::TypedFailureCapture,
    &'call mut Option<ModelSourceError<Admission, Domain, Visitor, Checkpoint>>,
    usize,
);

type LocalVerdict<'action, Domain> = dyn FnMut(&ModelOperation<'_, '_, '_, Domain>, SourceNode<'_>) -> Result<Projection, Domain>
    + 'action;

/// Evaluates a checked source model that returns only a verdict.
pub(super) struct UseLocalVerdict<'call, 'action, Domain>(
    pub(super) &'call mut LocalVerdict<'action, Domain>,
);

impl<T: SourceModel> DirectReplay<T, Infallible> for UseLocalVerdict<'_, '_, T::Error> {
    const DELIVERS_VALUE: bool = false;

    fn project(
        &mut self,
        context: &SourceContext<'_>,
        source: SourceNode<'_>,
        _: &mut ModelConsumer<'_, Infallible>,
    ) -> Result<Projection, ModelVisitError<T::Error, Infallible>> {
        type VerdictError<E> = ModelProjectionError<E>;
        type Local<E> = Result<ControlFlow<(), Projection>, VerdictError<E>>;
        type Provider<E> = Result<ControlFlow<(), ControlFlow<(), Projection>>, VerdictError<E>>;
        let visiting = size_of::<ModelOperation<'_, '_, '_, T::Error>>()
            + size_of::<Result<Projection, T::Error>>();
        let checking =
            size_of::<Projection>() + size_of::<Result<ControlFlow<()>, ProjectionError>>();
        // The raw action, success checkpoint and local result consume this
        // slot in sequence. The provider holds its own receive slot.
        let phase = visiting.max(checking).max(size_of::<Local<T::Error>>());
        let receiving = size_of::<Option<Local<T::Error>>>().max(size_of::<Provider<T::Error>>());
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<ModelOperation<'_, '_, '_, VerdictError<T::Error>>>(),
                size_of::<Option<precision_wire_model::TypedFailureCapture>>(),
                phase,
                receiving,
                size_of::<(&mut Self, SourceNode<'_>)>(),
            ],
        )
        .map_err(VerdictError::<T::Error>::from)?;
        let operation = ModelOperation::<VerdictError<T::Error>>::raw(context);
        let verdict = operation.with_local_construction(
            bytes,
            |_| {
                let projected = (self.0)(&ModelOperation::raw(context), source)
                    .map_err(|source| VerdictError::Domain { source })?;
                if projected == Projection::Completed
                    && context.checkpoint().map_err(VerdictError::from)?.is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                Ok(ControlFlow::Continue(projected))
            },
            VerdictError::from,
            || VerdictError::from(ProjectionError::UnreportedTypedFailure),
        )?;
        Ok(verdict.continue_value().unwrap_or(Projection::Stopped))
    }
}

/// Builds one model and holds all of its transported capacity during delivery.
pub(super) struct UseConstructed<'call, Consume>(pub(super) &'call mut Consume);

impl<T, V, Consume> DirectReplay<T, V> for UseConstructed<'_, Consume>
where
    T: SourceConstruction,
    V: Error + 'static,
    Consume: FnMut(&T::Value) -> Result<ControlFlow<()>, V>,
{
    fn project(
        &mut self,
        context: &SourceContext<'_>,
        source: SourceNode<'_>,
        _: &mut ModelConsumer<'_, V>,
    ) -> Result<Projection, ModelVisitError<T::Error, V>> {
        lend_constructed::<T, _, V>(
            context,
            &DirectNode(source),
            size_of::<DirectNode<'_>>() as u64,
            &mut *self.0,
        )
    }

    fn project_source_value<S: SourceValue + ?Sized>(
        &mut self,
        context: &SourceContext<'_>,
        source: &S,
    ) -> Option<Result<Projection, ModelVisitError<T::Error, V>>> {
        Some(lend_constructed::<T, S, V>(
            context,
            source,
            0,
            &mut *self.0,
        ))
    }
}

fn lend_constructed<T, S, V>(
    context: &SourceContext<'_>,
    source: &S,
    entrance_bytes: u64,
    consume: &mut impl FnMut(&T::Value) -> Result<ControlFlow<()>, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceConstruction,
    S: SourceValue + ?Sized,
    V: Error + 'static,
{
    #[expect(clippy::size_of_ref, reason = "the account holds the borrow itself")]
    let bytes = precision_wire_model::checked_workspace_size(
        entrance_bytes,
        &[
            size_of::<&S>(),
            size_of_val(&consume),
            size_of::<
                Result<ControlFlow<(), Result<ControlFlow<()>, V>>, ModelProjectionError<T::Error>>,
            >(),
        ],
    )
    .map_err(ModelProjectionError::<T::Error>::from)?;
    let _frame = context
        .reserve(1, bytes)
        .map_err(ModelProjectionError::<T::Error>::from)?;
    match precision_wire_model::with_constructed_model_value::<T, _, _>(context, source, consume)? {
        ControlFlow::Continue(Ok(ControlFlow::Continue(()))) => Ok(Projection::Completed),
        ControlFlow::Continue(Err(source)) => Err(ModelVisitError::Visitor { source }),
        ControlFlow::Continue(Ok(ControlFlow::Break(()))) | ControlFlow::Break(()) => {
            Ok(Projection::Stopped)
        }
    }
}

#[derive(Debug)]
struct DirectNode<'source>(SourceNode<'source>);

impl SourceValue for DirectNode<'_> {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        visitor(self.0)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
pub(super) fn visit_direct<T, A, V, C, Direct>(
    account: &ChargedPass<'_, '_, '_, A, ()>,
    cursor: &SourceCursor<'_, '_, '_, '_, A>,
    context: &SourceContext<'_>,
    capture: &precision_wire_model::TypedFailureCapture,
    checked: Option<&CheckedSourceCheckpoint<'_, '_, '_, A, C>>,
    visitor: &mut ModelConsumer<'_, V>,
    direct: &mut Direct,
    failure: &mut Option<ModelSourceError<A::Error, T::Error, V, C>>,
) -> Result<Projection, ReportedModelFailure>
where
    T: SourceModel,
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
    C: Error + 'static,
    Direct: DirectReplay<T, V>,
{
    type Selection = Result<Option<Projection>, ReportedModelFailure>;
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Option<Selection>>(),
            if Direct::DELIVERS_VALUE {
                0
            } else {
                size_of::<ModelObservation<T::Error, V>>()
            },
            size_of::<SourceNode<'_>>(),
            size_of::<&mut Direct>(),
            size_of::<&ChargedPass<'_, '_, '_, A, ()>>(),
            size_of::<&SourceContext<'_>>(),
            size_of::<&mut Option<Selection>>(),
            size_of::<&mut Option<ModelSourceError<A::Error, T::Error, V, C>>>(),
            size_of::<&mut dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, V>>(),
            size_of::<&precision_wire_model::TypedFailureCapture>(),
            size_of::<Option<&CheckedSourceCheckpoint<'_, '_, '_, A, C>>>(),
            size_of::<&SourceCursor<'_, '_, '_, '_, A>>(),
            size_of::<ControlFlow<()>>(),
            size_of::<Option<precision_resource_bounds::MemoryReservation<'_, '_, A>>>(),
        ],
    )
    .map_err(|source| {
        save_failure(
            failure,
            ModelSourceError::from(ModelProjectionError::from(source)),
        )
    })?;
    let frame = account.reserve_local(bytes);
    let traversal = cursor.traversal;
    let offset = cursor.offset;
    classify_prior::<A, T::Error, V, C>(capture, checked, traversal, offset, failure)?;
    if precision_wire_model::model_projection_checkpoint::<Infallible>()
        .map_err(|source| {
            save_failure(
                failure,
                ModelSourceError::from(source.map_domain(|never| match never {})),
            )
        })?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let Some(frame) = frame else {
        return Ok(Projection::Stopped);
    };
    let mut selected = None;
    let _ = cursor.visit_source_root(&mut |node| {
        let projected = direct.project(context, node, visitor);
        let outcome = classify::<A, T::Error, V, C>(
            capture,
            checked,
            traversal,
            offset,
            ModelObservation::Delivered(projected),
            failure,
        );
        let flow = if matches!(&outcome, Ok(Some(Projection::Completed))) {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        };
        selected = Some(outcome);
        flow
    });
    let selected = selected.transpose()?;
    drop(frame);
    classify_prior::<A, T::Error, V, C>(capture, checked, traversal, offset, failure)?;
    if precision_wire_model::model_projection_checkpoint::<Infallible>()
        .map_err(|source| {
            save_failure(
                failure,
                ModelSourceError::from(source.map_domain(|never| match never {})),
            )
        })?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    Ok(selected.flatten().unwrap_or(Projection::Stopped))
}

pub(super) struct VisitorState<
    'call,
    'account,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    Visitor,
> {
    pub(super) context: &'call SourceContext<'account>,
    pub(super) traversal: &'call SourceTraversal<'source, 'workspace, 'resources, A>,
    pub(super) visitor: &'call mut Visitor,
}

pub(super) fn visitor<
    'call,
    'account: 'call,
    'source: 'call,
    'workspace: 'call,
    'resources: 'workspace,
    A,
    Visitor,
    E,
>(
    state: VisitorState<'call, 'account, 'source, 'workspace, 'resources, A, Visitor>,
) -> impl FnMut(&dyn WireValue) -> Result<ControlFlow<()>, E> + 'call
where
    A: ResourceAdmission + ?Sized,
    Visitor: FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, E> + 'call,
    E: Error + 'static,
{
    move |value| {
        if state.traversal.failed() {
            return Ok(ControlFlow::Break(()));
        }
        match (state.visitor)(state.context, value) {
            Err(source) => {
                let failed = state.traversal.failed();
                if failed {
                    drop(source);
                    Ok(ControlFlow::Break(()))
                } else {
                    Err(source)
                }
            }
            success => success,
        }
    }
}

pub(super) fn sizes<
    'call,
    'account: 'call,
    'source: 'call,
    'workspace: 'call,
    'resources: 'workspace,
    A,
    Visitor,
    E,
    Callback,
    Constructor,
>(
    _: Constructor,
) -> Result<(u64, u64), precision_wire_model::ProjectionError>
where
    A: ResourceAdmission + ?Sized + 'resources,
    Visitor: 'call,
    E: Error + 'static,
    Constructor: FnOnce(
        VisitorState<'call, 'account, 'source, 'workspace, 'resources, A, Visitor>,
    ) -> Callback,
    Callback: FnMut(&dyn WireValue) -> Result<ControlFlow<()>, E>,
{
    let resident = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Callback>(),
                size_of::<&dyn WireValue>(),
                size_of::<&SourceContext<'account>>(),
                size_of::<Result<ControlFlow<()>, E>>(),
                size_of::<Result<ControlFlow<()>, E>>(),
                size_of::<ControlFlow<()>>(),
                size_of::<precision_resource_bounds::MemoryReservation<'_, 'resources, A>>(),
            ],
        )
    }?;
    // The original state moves once into the constructor. The callback
    // itself is already funded by the resident guard before construction.
    let setup = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<VisitorState<'call, 'account, 'source, 'workspace, 'resources, A, Visitor>>(
                ),
            ],
        )
    }?;
    Ok((resident, setup))
}

pub(super) const fn sizing_workspace_bytes() -> u64 {
    (size_of::<Result<(u64, u64), precision_wire_model::ProjectionError>>()
        + size_of::<(u64, u64)>()
        + size_of::<Result<u64, precision_wire_model::ProjectionError>>()) as u64
}

pub(super) fn support_bytes<A: ResourceAdmission + ?Sized>()
-> Result<u64, precision_wire_model::ProjectionError> {
    const {
        precision_wire_model::checked_workspace_size(
            sizing_workspace_bytes(),
            &[
                size_of::<u64>(),
                size_of::<u64>(),
                // The receiving slot serves both admissions. Construction owns the
                // setup guard there after consuming the second admission result.
                size_of::<Option<precision_resource_bounds::MemoryReservation<'_, '_, A>>>(),
                size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
            ],
        )
    }
}

/// The preparation and delivery replies occupy the same phase destination.
pub(super) enum ModelObservation<Domain: Error + 'static, Visitor: Error + 'static> {
    Pending(ModelVisitError<Domain, Visitor>),
    Delivered(Result<Projection, ModelVisitError<Domain, Visitor>>),
    None,
}

impl<Domain: Error + 'static, Visitor: Error + 'static> ModelObservation<Domain, Visitor> {
    pub(super) fn pending(value: Option<ModelVisitError<Domain, Visitor>>) -> Self {
        value.map_or(Self::None, Self::Pending)
    }
}

pub(super) fn classify_prior<A, Domain, Visitor, Checkpoint>(
    capture: &precision_wire_model::TypedFailureCapture,
    checked: Option<&CheckedSourceCheckpoint<'_, '_, '_, A, Checkpoint>>,
    traversal: &SourceTraversal<'_, '_, '_, A>,
    offset: usize,
    failure: &mut Option<ModelSourceError<A::Error, Domain, Visitor, Checkpoint>>,
) -> Result<(), ReportedModelFailure>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static,
{
    if let Some(source) = checked.and_then(CheckedSourceCheckpoint::take_failure) {
        return select_captured(
            capture,
            failure,
            ModelSourceError::Source {
                source: reported_checkpoint(traversal, offset, source),
            },
        )
        .map(|_| ());
    }
    if let Some(source) = take_traversal_failure(traversal) {
        return select_captured(
            capture,
            failure,
            ModelSourceError::Source {
                source: source.with_checkpoint_error(),
            },
        )
        .map(|_| ());
    }
    Ok(())
}

fn reported_checkpoint<A, C>(
    traversal: &SourceTraversal<'_, '_, '_, A>,
    offset: usize,
    source: C,
) -> SourceError<A::Error, Infallible, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    SourceError::Checkpoint {
        offset: traversal.checkpoint_offset().unwrap_or(offset),
        source,
    }
}

fn take_traversal_failure<A: ResourceAdmission + ?Sized>(
    traversal: &SourceTraversal<'_, '_, '_, A>,
) -> Option<SourceError<A::Error, Infallible>> {
    traversal.failure.borrow_mut().take()
}

pub(super) fn classify<A, Domain, Visitor, Checkpoint>(
    capture: &precision_wire_model::TypedFailureCapture,
    checked: Option<
        &super::super::checked_source_checkpoint::CheckedSourceCheckpoint<
            '_,
            '_,
            '_,
            A,
            Checkpoint,
        >,
    >,
    traversal: &SourceTraversal<'_, '_, '_, A>,
    offset: usize,
    observed: ModelObservation<Domain, Visitor>,
    failure: &mut Option<ModelSourceError<A::Error, Domain, Visitor, Checkpoint>>,
) -> Result<Option<Projection>, ReportedModelFailure>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static,
{
    use crate::codec::ModelSourceError;
    use precision_wire_model::ModelVisitError;

    if let Some(source) = checked.and_then(CheckedSourceCheckpoint::take_failure) {
        drop(observed);
        return select_captured(
            capture,
            failure,
            ModelSourceError::Source {
                source: reported_checkpoint(traversal, offset, source),
            },
        );
    }
    let observed = match observed {
        ModelObservation::Delivered(Err(ModelVisitError::Visitor { source })) => {
            return select_new(capture, failure, ModelSourceError::Visitor { source });
        }
        observed => observed,
    };
    if let Some(source) = take_traversal_failure(traversal) {
        drop(observed);
        return select_captured(
            capture,
            failure,
            ModelSourceError::Source {
                source: source.with_checkpoint_error(),
            },
        );
    }
    match observed {
        ModelObservation::Delivered(Ok(projected)) => Ok(Some(projected)),
        ModelObservation::Pending(source) | ModelObservation::Delivered(Err(source)) => {
            let source = match source {
                ModelVisitError::Model(source) => ModelSourceError::from(source),
                ModelVisitError::Visitor { source } => ModelSourceError::Visitor { source },
            };
            select_new(capture, failure, source)
        }
        ModelObservation::None => Ok(None),
    }
}

fn select_captured<
    Admission: Error + 'static,
    Domain: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static,
>(
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &mut Option<ModelSourceError<Admission, Domain, Visitor, Checkpoint>>,
    source: ModelSourceError<Admission, Domain, Visitor, Checkpoint>,
) -> Result<Option<Projection>, ReportedModelFailure> {
    if capture.owns_stop() {
        Err(save_failure(failure, source))
    } else {
        select_new(capture, failure, source)
    }
}

fn select_new<
    Admission: Error + 'static,
    Domain: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static,
>(
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &mut Option<ModelSourceError<Admission, Domain, Visitor, Checkpoint>>,
    source: ModelSourceError<Admission, Domain, Visitor, Checkpoint>,
) -> Result<Option<Projection>, ReportedModelFailure> {
    if capture.owns_stop() {
        return Ok(None);
    }
    match capture.capture() {
        Ok(true) => Err(save_failure(failure, source)),
        Ok(false) => Ok(None),
        Err(prior) => {
            drop(source);
            Err(save_failure(
                failure,
                ModelSourceError::from(precision_wire_model::ModelProjectionError::<Domain>::from(
                    prior,
                )),
            ))
        }
    }
}

pub(super) fn select_admission<A, Domain, Visitor, Checkpoint>(
    state: &mut AdmissionSelection<'_, '_, A::Error, Domain, Visitor, Checkpoint>,
    source: A::Error,
) where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    Visitor: Error + 'static,
    Checkpoint: Error + 'static,
{
    use crate::codec::{ModelSourceError, SourceError};

    match precision_wire_model::model_projection_checkpoint::<Domain>() {
        Ok(ControlFlow::Continue(())) => {
            let _ = select_new(
                state.0,
                state.1,
                ModelSourceError::Source {
                    source: SourceError::Admission {
                        offset: state.2,
                        source,
                    },
                },
            );
        }
        Ok(ControlFlow::Break(())) => {}
        Err(source) => {
            save_failure(state.1, ModelSourceError::from(source));
        }
    }
}
