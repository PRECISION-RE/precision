use crate::source::value_consumer::ValueConsumer;
use std::{cell::RefCell, convert::Infallible, error::Error, ops::ControlFlow};

use crate::source::model_protocol_producer::ModelAction;
use crate::traversal::root_protocol::{
    RootDelivery, local_root_workspace_bytes, try_root_protocol_located,
};
use crate::traversal::root_scope::{Located, RootScope, record_located};
use crate::{
    ModelOperation, ModelProjectionError, ModelVisitError, Projection, SourceContext, SourceModel,
    SourceNode, TypedFailureCapture, WireText, WireValue, select_failure,
};

pub(super) type Selection<Domain, Visitor> =
    RefCell<Option<crate::SelectedFailure<ModelVisitError<Domain, Visitor>>>>;
pub(super) type ModelErrorReporter<'reporter, Domain> =
    dyn Fn(&mut dyn FnMut() -> ModelProjectionError<Domain>) + 'reporter;

pub(super) type BufferedTextProjection<Domain> =
    fn(BufferedText<'_, '_, '_>) -> Result<ControlFlow<(), u64>, Domain>;

/// An original text occurrence passed to a declared model selector.
///
/// The local acquired visitor may lend its admitted comparison workspace.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct BufferedText<'call, 'account, 'source> {
    context: &'call SourceContext<'account>,
    text: BufferedTextKind<'source>,
}

#[derive(Clone, Copy, Debug)]
enum BufferedTextKind<'source> {
    Utf8(&'source str),
    AdmittedUtf8(&'source str),
    Characters(&'source dyn crate::WireCharacters),
    AdmittedCharacters(&'source dyn crate::WireCharacters),
}

impl BufferedText<'_, '_, '_> {
    /// Returns the original decoded byte length.
    #[must_use]
    pub fn utf8_len(self) -> usize {
        match self.text {
            BufferedTextKind::Utf8(text) | BufferedTextKind::AdmittedUtf8(text) => text.len(),
            BufferedTextKind::Characters(characters)
            | BufferedTextKind::AdmittedCharacters(characters) => characters.utf8_len(),
        }
    }

    /// Compares the original text under its source context.
    ///
    /// # Errors
    /// Original source admission or producer protocol refusal.
    pub fn try_equals(
        self,
        expected: &str,
    ) -> Result<ControlFlow<(), bool>, crate::ProjectionError> {
        match self.text {
            BufferedTextKind::Utf8(text) => {
                WireText::Utf8(text).try_equals_in(expected, self.context)
            }
            BufferedTextKind::AdmittedUtf8(text) => {
                WireText::Utf8(text).compare_in_context(expected, Some(self.context), true)
            }
            BufferedTextKind::Characters(text) => {
                WireText::Characters(text).try_equals_in(expected, self.context)
            }
            BufferedTextKind::AdmittedCharacters(text) => {
                WireText::Characters(text).compare_in_context(expected, Some(self.context), true)
            }
        }
    }
}

pub(super) struct BufferedTextAction<'visitor, Domain: Error + 'static, Visitor: Error + 'static> {
    pub(super) project: BufferedTextProjection<Domain>,
    pub(super) workspace: fn() -> Result<u64, crate::ProjectionError>,
    pub(super) consumer_bytes: usize,
    pub(super) consume: &'visitor mut dyn FnMut(u64) -> Result<ControlFlow<()>, Visitor>,
}

/// The frames one acquired text is delivered under, and the text as the delivery reads it.
///
/// `phases` holds the bytes of the delivery, of the finish, of the reply that is not pending yet and of what the
/// caller admitted.
fn buffered_text_workspace<
    'call,
    'account,
    'text,
    Domain: Error + 'static,
    Visitor: Error + 'static,
>(
    context: &'call SourceContext<'account>,
    label: WireText<'text>,
    selector: u64,
    [delivery, finishing, pending_reply, admitted_delivery]: [usize; 4],
) -> Result<(u64, u64, BufferedText<'call, 'account, 'text>), crate::ProjectionError> {
    use crate::traversal::visitation_protocol::{
        MAX_COMPACT_PLAIN_COMPARISON_BYTES, character_comparison_workspace,
        plain_comparison_workspace,
    };
    // Only the ordinal crosses from the selector to delivery. The
    // selected failure moves to the existing outer destination.
    let reply =
        size_of::<Result<ControlFlow<(), u64>, Domain>>().saturating_sub(pending_reply) as u64;
    let selecting_tag = selector
        .checked_add(reply)
        .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)?;
    // The local operation moves its label into the selector. Its
    // incoming storage is retired before the selector returns an ordinal.
    let phase = delivery
        .max(finishing)
        .max(size_of::<BufferedText<'_, '_, '_>>());
    let local = selecting_tag.max(phase as u64);
    // The acquired label is already present at admission. Only selection
    // and delivery enter after the provider has selected an admission result.
    let label_bytes = size_of::<BufferedText<'_, '_, '_>>();
    let delivery_state = crate::checked_workspace_size(
        label_bytes as u64,
        &[
            size_of::<(
                &SourceContext<'_>,
                &mut BufferedTextAction<'_, Domain, Visitor>,
            )>(),
            size_of::<(&TypedFailureCapture, &Selection<Domain, Visitor>)>(),
            size_of::<u64>(),
        ],
    )?;
    let resident = crate::checked_workspace_size(
        delivery_state.saturating_sub(admitted_delivery as u64),
        &[context.local_scratch_guard_bytes()],
    )?;
    // Lend only spare reply space already admitted for the selector.
    // A comparison requiring its own admission reaches the original
    // length and source checkpoint first, exactly as in the ordinary path.
    let spare_reply = (local - selector)
        .checked_add(pending_reply as u64)
        .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)?;
    let can_reuse_reply = context.can_reuse_local_comparison();
    let text = match label {
        WireText::Utf8(text)
            if can_reuse_reply
                && text.len() <= MAX_COMPACT_PLAIN_COMPARISON_BYTES
                && plain_comparison_workspace() <= spare_reply =>
        {
            BufferedTextKind::AdmittedUtf8(text)
        }
        WireText::Utf8(text) => BufferedTextKind::Utf8(text),
        WireText::Characters(text)
            if can_reuse_reply && character_comparison_workspace()? <= spare_reply =>
        {
            BufferedTextKind::AdmittedCharacters(text)
        }
        WireText::Characters(text) => BufferedTextKind::Characters(text),
    };
    Ok((
        resident,
        local - label_bytes as u64,
        BufferedText { context, text },
    ))
}

/// Delivers a scalar from one acquired text root under the existing failure selection.
pub(super) fn visit_buffered_text<Domain: Error + 'static, Visitor: Error + 'static>(
    context: &SourceContext<'_>,
    label: WireText<'_>,
    action: &mut BufferedTextAction<'_, Domain, Visitor>,
    capture: &TypedFailureCapture,
    selected: &Selection<Domain, Visitor>,
    admitted_delivery: usize,
) -> ControlFlow<()> {
    // The enclosing source operation admits the selected cause separately.
    // While the original text or scalar consumer runs, neither can write
    // that destination. The local cause moves there after selection.
    let pending_reply = if selected.borrow().is_none() {
        size_of::<Option<crate::SelectedFailure<ModelVisitError<Domain, Visitor>>>>()
    } else {
        0
    };
    let delivery = size_of::<(&mut dyn FnMut(u64) -> Result<ControlFlow<()>, Visitor>, u64)>()
        + size_of::<Result<ControlFlow<()>, Visitor>>().saturating_sub(pending_reply);
    let selecting = size_of::<Domain>()
        .max(size_of::<Visitor>())
        .saturating_sub(pending_reply)
        + size_of::<Result<bool, Located>>();
    let finishing = selecting
        .max(size_of::<ModelVisitError<Domain, Visitor>>().saturating_sub(pending_reply))
        .max(size_of::<Result<ControlFlow<(), ControlFlow<()>>, Located>>());
    let phases = [delivery, finishing, pending_reply, admitted_delivery];
    let workspace = (action.workspace)().and_then(|selector| {
        buffered_text_workspace::<Domain, Visitor>(context, label, selector, phases)
    });
    let result = workspace
        .map_err(record_located)
        .and_then(|(resident, additional, label)| {
            context.with_local_text_scratch_phases(
                resident,
                additional,
                move || {
                    if crate::traversal::projection_checkpoint_located()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    let ordinal = match (action.project)(label) {
                        Ok(ControlFlow::Continue(ordinal)) => ordinal,
                        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                        Err(source) => {
                            select_failure(capture, selected, || {
                                ModelVisitError::Model(ModelProjectionError::Domain { source })
                            });
                            return Ok(ControlFlow::Break(()));
                        }
                    };
                    let delivered =
                        deliver_checked_consumer(context, || match (action.consume)(ordinal) {
                            Ok(flow) => flow,
                            Err(source) => {
                                select_failure(capture, selected, || ModelVisitError::Visitor {
                                    source,
                                });
                                ControlFlow::Break(())
                            }
                        });
                    if crate::traversal::projection_checkpoint_located()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    Ok(delivered)
                },
                record_located,
            )
        });
    match result {
        Ok(ControlFlow::Continue(flow)) => flow,
        Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
        Err(source) => {
            select_failure(capture, selected, || ModelVisitError::Model(source.into()));
            ControlFlow::Break(())
        }
    }
}

/// A direct model operation that can use bounded state admitted by its caller.
pub type LocalModelAction<'action, Domain> = dyn FnMut(
        &ModelOperation<'_, '_, '_, Domain>,
        SourceNode<'_>,
        &mut crate::ModelVisitor<'_>,
    ) -> Result<Projection, Domain>
    + 'action;

/// Visits one direct model on a node already available to its caller.
///
/// The original account admits synchronous model and root protocol state before model entry.
/// The caller retains the node, consumer environment and receiving result through the call.
///
/// # Errors
/// Original admission, direct model, consumer or root protocol refusal.
pub fn try_project_local_model_source<T: SourceModel, V: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    consumer: ValueConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>> {
    if crate::check_direct_model::<T>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    visit_with_action(
        context,
        source,
        consumer,
        0,
        (),
        crate::source::model_projection::direct::<T>,
    )
}

/// Runs a caller-supplied operation through the same checked direct model boundary.
///
/// The caller owns the action environment, consumer and receiving result. The declared
/// model determines the source contract and error type.
///
/// # Errors
/// Original admission, direct model, consumer or root protocol refusal.
pub fn try_project_local_model_action<T: SourceModel, V: Error + 'static>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    action: &mut LocalModelAction<'_, T::Error>,
    consumer: ValueConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>> {
    if crate::check_direct_model::<T>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    visit_with_action(
        context,
        (source, action),
        consumer,
        0,
        (),
        |operation, (source, action), visitor| {
            operation
                .with_child(
                    |source| ModelProjectionError::Domain { source },
                    |child| action(child, source, visitor).map(ControlFlow::Continue),
                )
                .map(|outcome| outcome.continue_value().unwrap_or(Projection::Stopped))
        },
    )
}

/// Visits a payload whose buffered acquisition is already held by the caller.
///
/// The caller owns the original acquisition, consumer environment and receiving
/// result. This operation admits only the synchronous model and delivery scope.
///
/// # Errors
/// Original workspace, model, consumer, capability or root protocol refusal.
pub fn try_project_local_acquired_model_source<T: SourceModel, V: Error + 'static>(
    context: &SourceContext<'_>,
    source: crate::BufferedSource<'_>,
    consumer: ValueConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>> {
    if check_local_acquired_model::<T>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    visit_with_action(context, source, consumer, 0, (), T::with_acquired_source)
}

pub(super) fn check_local_acquired_model<T: SourceModel>()
-> Result<ControlFlow<()>, ModelProjectionError<T::Error>> {
    let progress = crate::model_projection_checkpoint::<T::Error>()?;
    if progress.is_break() {
        return Ok(progress);
    }
    if T::SOURCE_CONTRACT != crate::SourceContract::Buffered {
        return Err(ModelProjectionError::Acquisition {
            source: crate::BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnsupportedModel {
                    target: std::any::type_name::<T>(),
                },
            ),
        });
    }
    Ok(progress)
}

pub(in crate::source) fn try_project_local_model_source_with_setup<
    'account,
    T: SourceModel,
    V: Error + 'static,
>(
    context: &SourceContext<'account>,
    source: SourceNode<'_>,
    consumer: ValueConsumer<'_, V>,
    setup: Option<crate::ScratchGrant<'account>>,
) -> Result<Projection, ModelVisitError<T::Error, V>> {
    let Some(setup) = setup else {
        return try_project_local_model_source::<T, V>(context, source, consumer);
    };
    if crate::check_direct_model::<T>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    visit_with_action(
        context,
        source,
        consumer,
        0,
        setup,
        crate::source::model_projection::direct::<T>,
    )
}

pub(in crate::source) fn project_local_buffered_model_source<
    'account,
    T: crate::BufferedSourceModel,
>(
    context: &SourceContext<'account>,
    source: crate::BufferedSource<'_>,
    consumer: &mut crate::ModelVisitor<'_>,
    setup: Option<crate::ScratchGrant<'account>>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    project_local_model_with_setup(
        context,
        source,
        crate::source::model_projection::buffered::<T>,
        consumer,
        setup,
    )
}

pub(in crate::source) fn project_local_model_with_setup<Source, Domain, Setup>(
    context: &SourceContext<'_>,
    source: Source,
    action: ModelAction<Source, Domain>,
    consumer: &mut crate::ModelVisitor<'_>,
    setup: Setup,
) -> Result<Projection, ModelProjectionError<Domain>>
where
    Domain: Error + 'static,
{
    let mut adapter = |value: &dyn WireValue| Ok(consumer(value));
    let adapter_bytes = size_of_val(&adapter);
    match visit_with_action::<_, _, Infallible, _>(
        context,
        source,
        &mut adapter,
        adapter_bytes,
        setup,
        action,
    ) {
        Ok(projected) => Ok(projected),
        Err(ModelVisitError::Model(source)) => Err(source),
        Err(ModelVisitError::Visitor { source }) => match source {},
    }
}

fn visit_with_action<Source, Domain, Visitor, Setup>(
    context: &SourceContext<'_>,
    source: Source,
    consumer: ValueConsumer<'_, Visitor>,
    // The caller owns its consumer environment. Include only the internal adapter.
    adapter_bytes: usize,
    setup: Setup,
    action: ModelAction<Source, Domain>,
) -> Result<Projection, ModelVisitError<Domain, Visitor>>
where
    Domain: Error + 'static,
    Visitor: Error + 'static,
{
    let _scope = RootScope::enter();
    let preparation = crate::checked_workspace_size(0, &[size_of::<Setup>(), size_of::<Setup>()])
        .map_err(record_located)
        .map_err(ModelProjectionError::from)?;
    let bytes = model_visit_body_bytes::<Source, Domain, Visitor>()
        .and_then(|active| {
            // Only a located protocol result goes through the provider continuation.
            // The selected model or consumer cause has one admitted destination.
            let provider_reply = size_of::<Option<Result<Projection, Located>>>()
                .max(size_of::<Result<ControlFlow<(), Projection>, Located>>());
            let running = crate::checked_workspace_size(active, &[provider_reply])?;
            let transfer = size_of::<Result<Projection, ModelVisitError<Domain, Visitor>>>() as u64;
            crate::checked_workspace_size(
                running.max(transfer),
                &[
                    context.local_scratch_guard_bytes(),
                    size_of::<RootScope>(),
                    adapter_bytes,
                    size_of::<Option<TypedFailureCapture>>(),
                    size_of::<Option<Selection<Domain, Visitor>>>(),
                ],
            )
        })
        .map_err(record_located)
        .map_err(ModelProjectionError::from)?;
    let mut capture = None;
    let mut selected = None;
    let visited = context.with_prepared_local_scratch(
        bytes,
        preparation,
        |prepared| {
            let capture = capture.insert(TypedFailureCapture::new());
            let selected = selected.insert(Selection::<Domain, Visitor>::default());
            drop(setup);
            prepared.complete();
            if crate::traversal::projection_checkpoint_located()?.is_break() {
                return Ok(Projection::Stopped);
            }
            Ok(project_model(
                context, source, action, consumer, capture, selected,
            ))
        },
        record_located,
    );
    match selected.and_then(Selection::into_inner) {
        Some(crate::SelectedFailure::Failure(source)) => Err(source),
        Some(crate::SelectedFailure::Source(source)) => {
            Err(source.map_domain(|never| match never {}).into())
        }
        None => Ok(visited
            .map_err(ModelProjectionError::from)?
            .continue_value()
            .unwrap_or(Projection::Stopped)),
    }
}

pub(super) fn visit_with_selected_action<Source, Domain, Visitor>(
    context: &SourceContext<'_>,
    source: Source,
    action: ModelAction<Source, Domain>,
    consumer: ValueConsumer<'_, Visitor>,
    capture: &TypedFailureCapture,
    selected: &Selection<Domain, Visitor>,
) -> Result<Projection, ModelProjectionError<Domain>>
where
    Domain: Error + 'static,
    Visitor: Error + 'static,
{
    // Model failures have a typed owner. This frame transports only located
    // faults that occur while admitting or executing the visit.
    let bytes = model_visit_body_bytes::<Source, Domain, Visitor>()
        .and_then(|bytes| {
            let reply = size_of::<Option<Result<Projection, Located>>>()
                .max(size_of::<Result<ControlFlow<(), Projection>, Located>>());
            crate::checked_workspace_size(bytes, &[context.local_scratch_guard_bytes(), reply])
        })
        .map_err(record_located)?;
    let visited = context.with_local_scratch(
        bytes,
        || {
            if crate::traversal::projection_checkpoint_located()?.is_break() {
                return Ok(Projection::Stopped);
            }
            Ok(project_model(
                context, source, action, consumer, capture, selected,
            ))
        },
        record_located,
    )?;
    Ok(visited.continue_value().unwrap_or(Projection::Stopped))
}

fn model_visit_body_bytes<Source, Domain, Visitor>() -> Result<u64, crate::ProjectionError>
where
    Domain: Error + 'static,
    Visitor: Error + 'static,
{
    // The root has one reply in flight. A consumer can report its cause
    // during the action. A model can report its own cause when it returns.
    // The selected failure moves into the enclosing, already admitted slot.
    let model_reply = size_of::<Result<ControlFlow<(), Projection>, Domain>>()
        .max(size_of::<Option<Domain>>())
        .max(size_of::<
            Result<ControlFlow<(), Projection>, ModelProjectionError<Domain>>,
        >())
        .max(size_of::<Result<Projection, ModelProjectionError<Domain>>>())
        .max(size_of::<Option<ModelProjectionError<Domain>>>());
    let consumer_reply =
        size_of::<Result<ControlFlow<()>, Visitor>>().max(size_of::<Option<Visitor>>());
    local_root_workspace_bytes::<Infallible>().and_then(|bytes| {
        crate::checked_workspace_size(
            bytes,
            &[
                model_reply.max(consumer_reply),
                size_of::<ModelAction<Source, Domain>>(),
                size_of::<&SourceContext<'_>>(),
                size_of::<(&TypedFailureCapture, &Selection<Domain, Visitor>)>(),
                size_of::<(
                    &SourceContext<'_>,
                    Source,
                    ModelAction<Source, Domain>,
                    &Selection<Domain, Visitor>,
                    &TypedFailureCapture,
                    &mut dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
                )>(),
                size_of::<(
                    &mut RootDelivery<'_>,
                    &mut dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
                    &Selection<Domain, Visitor>,
                    &TypedFailureCapture,
                )>(),
                size_of::<ModelOperation<'_, '_, '_, ModelProjectionError<Domain>>>(),
                size_of::<ModelOperation<'_, '_, '_, Domain>>(),
                size_of::<&mut dyn FnMut() -> ModelProjectionError<Domain>>(),
                size_of::<&dyn WireValue>(),
                size_of::<ControlFlow<()>>(),
            ],
        )
    })
}

#[expect(
    clippy::expect_used,
    reason = "the failure is selected once by the reporter"
)]
fn project_model<Source, Domain: Error + 'static, Visitor: Error + 'static>(
    context: &SourceContext<'_>,
    source: Source,
    action: ModelAction<Source, Domain>,
    consumer: ValueConsumer<'_, Visitor>,
    capture: &TypedFailureCapture,
    selected: &Selection<Domain, Visitor>,
) -> Projection {
    let report = |construct: &mut dyn FnMut() -> ModelProjectionError<Domain>| {
        select_failure(capture, selected, || ModelVisitError::Model(construct()));
    };
    let operation = ModelOperation::checked(context, &report);
    // Source moves into the one-shot producer. Its decoded model and
    // visitor keep the original account through delivery.
    let projected = try_root_protocol_located(|deliver| {
        let mut visit = |value: &dyn WireValue| {
            deliver(&mut || {
                deliver_checked_consumer(context, || match consumer(value) {
                    Ok(flow) => flow,
                    Err(source) => {
                        let mut source = Some(source);
                        select_failure(capture, selected, || ModelVisitError::Visitor {
                            source: source
                                .take()
                                .expect("first consumer failure is selected once"),
                        });
                        ControlFlow::Break(())
                    }
                })
            })
        };
        Ok::<_, Infallible>(match action(&operation, source, &mut visit) {
            Ok(projected) => projected.into(),
            Err(source) => {
                let mut source = Some(source);
                report(&mut || source.take().expect("first model failure is selected once"));
                ControlFlow::Break(())
            }
        })
    });
    match projected {
        Ok(Ok(projected)) => projected,
        Ok(Err(never)) => match never {},
        Err(source) => {
            select_failure(capture, selected, || ModelVisitError::Model(source.into()));
            Projection::Stopped
        }
    }
}

pub(super) fn visit_with_reported_action<Source, Domain: Error + 'static>(
    context: &SourceContext<'_>,
    source: Source,
    action: ModelAction<Source, Domain>,
    consumer: &mut crate::ModelVisitor<'_>,
    report: &ModelErrorReporter<'_, Domain>,
) -> ControlFlow<()> {
    // The action's failure moves into the reporter only after the action
    // returns. The scratch provider also returns its located result once.
    let report_reply = size_of::<Option<ModelProjectionError<Domain>>>()
        + size_of::<&mut Option<ModelProjectionError<Domain>>>();
    let model_reply =
        size_of::<Result<Projection, ModelProjectionError<Domain>>>().max(report_reply);
    let provider_checkpoint =
        size_of::<Option<Projection>>() + size_of::<Result<ControlFlow<()>, Located>>();
    let provider_reply = size_of::<Option<Result<Projection, Located>>>()
        .max(size_of::<Result<ControlFlow<(), Projection>, Located>>())
        .max(provider_checkpoint);
    let bytes = local_root_workspace_bytes::<Infallible>()
        .and_then(|bytes| {
            crate::checked_workspace_size(
                bytes,
                &[
                    size_of::<(&SourceContext<'_>, Source, ModelAction<Source, Domain>)>(),
                    size_of::<&mut crate::ModelVisitor<'_>>(),
                    size_of::<&ModelErrorReporter<'_, Domain>>(),
                    size_of::<(
                        &SourceContext<'_>,
                        Source,
                        ModelAction<Source, Domain>,
                        &mut crate::ModelVisitor<'_>,
                        &ModelErrorReporter<'_, Domain>,
                    )>(),
                    size_of::<(
                        &mut RootDelivery<'_>,
                        &SourceContext<'_>,
                        &mut crate::ModelVisitor<'_>,
                    )>(),
                    size_of::<ModelOperation<'_, '_, '_, ModelProjectionError<Domain>>>(),
                    model_reply,
                    size_of::<&mut dyn FnMut() -> ModelProjectionError<Domain>>(),
                    context.local_scratch_guard_bytes(),
                    provider_reply,
                ],
            )
        })
        .map_err(record_located);
    let projected = bytes.and_then(|bytes| {
        context.with_local_scratch(
            bytes,
            || {
                if crate::traversal::projection_checkpoint_located()?.is_break() {
                    return Ok(Projection::Stopped);
                }
                Ok(project_reported_model(
                    context, source, action, consumer, report,
                ))
            },
            record_located,
        )
    });
    match projected {
        Ok(ControlFlow::Continue(projected)) => projected.into(),
        Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
        Err(source) => {
            report(&mut || source.into());
            ControlFlow::Break(())
        }
    }
}

#[expect(
    clippy::expect_used,
    reason = "the failure is selected once by the reporter"
)]
fn project_reported_model<Source, Domain: Error + 'static>(
    context: &SourceContext<'_>,
    source: Source,
    action: ModelAction<Source, Domain>,
    consumer: &mut crate::ModelVisitor<'_>,
    report: &ModelErrorReporter<'_, Domain>,
) -> Projection {
    let operation = ModelOperation::checked(context, &report);
    let projected = try_root_protocol_located(|deliver| {
        let mut visit = |value: &dyn WireValue| {
            deliver(&mut || deliver_checked_consumer(context, || consumer(value)))
        };
        let projected = action(&operation, source, &mut visit);
        Ok::<_, Infallible>(match projected {
            Ok(projected) => projected.into(),
            Err(source) => {
                let mut source = Some(source);
                report(&mut || source.take().expect("first model failure is selected once"));
                ControlFlow::Break(())
            }
        })
    });
    match projected {
        Ok(Ok(projected)) => projected,
        Ok(Err(never)) => match never {},
        Err(source) => {
            report(&mut || source.into());
            Projection::Stopped
        }
    }
}

fn deliver_checked_consumer(
    context: &SourceContext<'_>,
    consume: impl FnOnce() -> ControlFlow<()>,
) -> ControlFlow<()> {
    let outcome = match context.local_source_checkpoint() {
        Ok(Some(ControlFlow::Continue(()))) => return consume(),
        Ok(Some(ControlFlow::Break(()))) => return ControlFlow::Break(()),
        Err(source) => Err(source),
        Ok(None) => {
            // The original provider still admits this concrete consumer event.
            crate::checked_workspace_size(
                0,
                &[
                    size_of_val(&consume),
                    size_of::<ControlFlow<()>>(),
                    size_of::<Result<ControlFlow<()>, crate::ProjectionError>>(),
                    size_of::<Result<ControlFlow<(), ControlFlow<()>>, crate::ProjectionError>>(),
                ],
            )
            .and_then(|bytes| {
                context.with_local_scratch(bytes, || Ok(consume()), std::convert::identity)
            })
        }
    };
    match outcome {
        Ok(ControlFlow::Continue(flow)) => flow,
        Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
        Err(source) => {
            record_located(source);
            ControlFlow::Break(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fmt};

    use super::*;
    use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

    #[derive(Debug)]
    struct SelectorError {
        _reply: [u8; 128],
    }

    impl fmt::Display for SelectorError {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("unexpected tag selector failure")
        }
    }

    impl Error for SelectorError {}

    #[derive(Debug)]
    struct SelectorAccount {
        loan: bool,
        stop_at: Option<usize>,
        limit: u64,
        offered: Cell<u64>,
        checks: Cell<usize>,
        compared_in_frame: Cell<bool>,
    }

    impl ScratchAccount for SelectorAccount {
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            panic!("the tag selector uses its admitted local frame")
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            panic!("the tag selector never took an owned scratch receipt")
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            panic!("the tag selector does not collect entries")
        }

        fn can_reuse_local_comparison(&self) -> bool {
            self.loan
        }

        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            let check = self.checks.get();
            self.checks.set(check + 1);
            Some(if self.stop_at == Some(check) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            })
        }

        fn local_scratch_guard_bytes(&self) -> usize {
            0
        }

        fn with_local_scratch(
            &self,
            bytes: u64,
            resume: &mut dyn FnMut(),
        ) -> Result<(), ScratchRefusal> {
            assert_eq!(
                self.offered.replace(bytes),
                0,
                "the comparison acquires no additional frame"
            );
            if bytes > self.limit {
                return Err(ScratchRefusal);
            }
            resume();
            Ok(())
        }
    }

    #[test]
    fn buffered_comparison_uses_only_the_original_selector_budget() {
        #[derive(Debug)]
        struct DecodedTag;

        impl crate::WireCharacters for DecodedTag {
            fn utf8_len(&self) -> usize {
                "tæg".len()
            }

            fn visit_characters(&self, visit: &mut crate::CharacterVisitor<'_>) -> ControlFlow<()> {
                for character in "tæg".chars() {
                    visit(character)?;
                }
                ControlFlow::Continue(())
            }
        }

        #[expect(
            clippy::unnecessary_wraps,
            reason = "the signature of the callback it stands for"
        )]
        #[expect(clippy::result_large_err, reason = "the error of the route under test")]
        fn project(text: BufferedText<'_, '_, '_>) -> Result<ControlFlow<(), u64>, SelectorError> {
            Ok(text
                .try_equals("tæg")
                .expect("comparison remains admitted")
                .map_continue(u64::from))
        }

        let run = |text, loan, stop_at, limit, expected: Option<u64>| {
            let account = SelectorAccount {
                loan,
                stop_at,
                limit,
                offered: Cell::new(0),
                checks: Cell::new(0),
                compared_in_frame: Cell::new(false),
            };
            let context = SourceContext::charged(&account);
            let capture = TypedFailureCapture::new();
            let selected = Selection::<SelectorError, Infallible>::default();
            let mut consume = |ordinal| {
                assert_eq!(Some(ordinal), expected);
                account.compared_in_frame.set(true);
                Ok(ControlFlow::Continue(()))
            };
            let mut action = BufferedTextAction {
                project,
                workspace: || Ok(size_of::<BufferedText<'_, '_, '_>>() as u64),
                consumer_bytes: size_of_val(&consume),
                consume: &mut consume,
            };
            let result = visit_buffered_text(&context, text, &mut action, &capture, &selected, 0);
            assert!(selected.borrow().is_none());
            assert_eq!(result.is_break(), expected.is_none());
            assert_eq!(account.compared_in_frame.get(), expected.is_some());
            (account.offered.get(), account.checks.get())
        };
        let (original, checks) = run(WireText::Utf8("tæg"), false, Some(0), u64::MAX, None);
        assert_eq!(checks, 1);
        for text in [WireText::Utf8("tæg"), WireText::Characters(&DecodedTag)] {
            assert_eq!(run(text, true, Some(0), original, None), (original, 1));
            assert_eq!(run(text, true, Some(2), original, None), (original, 3));
            assert_eq!(run(text, true, None, original, Some(1)), (original, 5));
        }
        assert_eq!(
            run(WireText::Utf8("tåg"), true, None, original, Some(0)),
            (original, 4)
        );
    }
}
