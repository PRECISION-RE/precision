use super::construction_capacity::ConstructionCapacity;
use super::model_source_value::{replay_contract, route_model_entrance};
use super::{
    Buffered, BufferedConsumption, BufferedModelError, BufferedSourceConstruction,
    ConstructionContext, ModelEntrance, ModelProjectionError, SourceConstruction, SourceModel,
    SourceValue,
};
use crate::Projection;
use crate::{SourceContext, SourceContract};
use std::{cell::RefCell, error::Error, ops::ControlFlow};

fn construction_reporter_bytes<Domain: Error + 'static>(
    receives_capacity: bool,
) -> Result<u64, crate::ProjectionError> {
    // TODO: Admit deferred selector inputs, mapped failure and handoff carriers.
    let bytes = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<(&crate::TypedFailureCapture, &ConstructionSelection<Domain>)>(),
                size_of::<crate::ModelOperation<'_, '_, '_, ModelProjectionError<Domain>>>(),
                size_of::<ConstructionSelection<Domain>>(),
                size_of::<Option<crate::SelectedFailure<ModelProjectionError<Domain>>>>(),
            ],
        )
    }?;
    if receives_capacity {
        crate::checked_workspace_size(
            bytes,
            &[size_of::<
                super::model_operation::ConstructionReporter<'_, '_, ModelProjectionError<Domain>>,
            >()],
        )
    } else {
        Ok(bytes)
    }
}

/// Constructs one owned value through the entrance that its model declares.
///
/// The entrance routing is the one owner shared with projection.
/// A stopped source returns `ControlFlow::Break` without a value.
/// The caller owns returned value storage through its final transfer.
///
/// # Errors
/// Original workspace, model, acquisition or source/model protocol refusal.
pub fn construct_model_value<T: SourceConstruction, S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
) -> Result<ControlFlow<(), T::Value>, ModelProjectionError<T::Error>> {
    construct_value_in_context::<T, S>(
        ConstructionContext {
            context,
            capacity: None,
        },
        source,
    )
}

pub(super) fn construct_value_in_context<T: SourceConstruction, S: SourceValue + ?Sized>(
    authority: ConstructionContext<'_, '_, '_>,
    source: &S,
) -> Result<ControlFlow<(), T::Value>, ModelProjectionError<T::Error>> {
    construct_value_with_consumption::<T, S>(authority, source, None)
}

/// The value of a buffered construction, a stop, or its refusal.
pub(super) type BufferedConstruction<T> = Result<
    ControlFlow<(), <T as BufferedSourceConstruction>::Value>,
    ModelProjectionError<BufferedModelError<<T as crate::BufferedSourceModel>::Error>>,
>;

pub(super) fn construct_owned_model_value<T: BufferedSourceConstruction>(
    context: &SourceContext<'_>,
    source: &dyn SourceValue,
) -> BufferedConstruction<T> {
    construct_value_with_consumption::<Buffered<T>, _>(
        ConstructionContext {
            context,
            capacity: None,
        },
        source,
        Some(BufferedConsumption::Owned),
    )
}

fn construct_value_with_consumption<T: SourceConstruction, S: SourceValue + ?Sized>(
    authority: ConstructionContext<'_, '_, '_>,
    source: &S,
    consumption: Option<BufferedConsumption>,
) -> Result<ControlFlow<(), T::Value>, ModelProjectionError<T::Error>> {
    let context = authority.context();
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let reporter = construction_reporter_bytes::<T::Error>(authority.capacity.is_some())
        .map_err(crate::traversal::root_scope::record_located)?;
    match context.local_source_checkpoint()? {
        Some(ControlFlow::Continue(())) => {
            let contract = replay_contract::<T, S>(context, source);
            let bytes = local_construction_bytes::<T, S>(
                reporter,
                contract,
                context.local_scratch_guard_bytes(),
            )
            .map_err(crate::traversal::root_scope::record_located)?;
            return crate::ModelOperation::raw(context).with_local_construction(
                bytes,
                |capture| {
                    construct_scoped_value::<T, S>(
                        capture,
                        authority,
                        source,
                        contract,
                        consumption,
                        construct_locally::<T, S>,
                    )
                },
                ModelProjectionError::from,
                || ModelProjectionError::Protocol {
                    source: crate::ProjectionError::UnreportedTypedFailure,
                },
            );
        }
        Some(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        None => {}
    }
    // TODO: Admit the preceding factory attempt and retire consumed setup before nested execution.
    let bytes = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<ConstructInvocation<'_, '_, '_, S>>(),
                size_of::<ConstructInvocation<'_, '_, '_, S>>(),
                size_of::<ConstructState<'_, '_, '_, T::Value, T::Error>>(),
                size_of::<ConstructionRoute<T, S>>(),
                size_of::<Option<T::Value>>(),
                size_of::<crate::TypedFailureCapture>(),
                size_of::<
                    fn(
                        &crate::TypedFailureCapture,
                        ConstructInvocation<'_, '_, '_, S>,
                    )
                        -> Result<ControlFlow<(), T::Value>, ModelProjectionError<T::Error>>,
                >(),
                size_of::<
                    for<'node, 'scope> fn(
                        &mut ConstructState<'_, '_, '_, T::Value, T::Error>,
                        ModelEntrance<'node, 'scope>,
                    )
                        -> Result<Projection, ModelProjectionError<T::Error>>,
                >(),
                size_of::<Result<ControlFlow<(), T::Value>, ModelProjectionError<T::Error>>>(),
                size_of::<
                    Result<
                        ControlFlow<(), T::Value>,
                        crate::TypedFailureBoundaryError<ModelProjectionError<T::Error>>,
                    >,
                >(),
                size_of::<Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>>(),
            ],
        )
    }
    .map_err(crate::traversal::root_scope::record_located)?;
    let bytes = bytes
        .checked_add(reporter)
        .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)
        .map_err(crate::traversal::root_scope::record_located)?;
    let frame = context.reserve(1, bytes);
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame?;
    let invocation = ConstructInvocation {
        authority,
        source,
        consumption,
        frame,
    };
    crate::with_typed_failure_state(invocation, construct_scoped::<T, S>).map_err(|error| {
        match error {
            crate::TypedFailureBoundaryError::Operation(source) => source,
            crate::TypedFailureBoundaryError::Unreported => ModelProjectionError::Protocol {
                source: crate::ProjectionError::UnreportedTypedFailure,
            },
        }
    })
}

/// Delivers an owned construction after its source protocol accepts, with its original capacities live.
///
/// The receiving value and any transported grants remain under the original account until
/// the scoped visitor finishes. The caller retains its visitor and receiving result storage.
///
/// # Errors
/// Original source, model or construction destination refusal.
///
/// # Panics
/// A construction that reports its acceptance without installing a value.
#[expect(
    clippy::expect_used,
    reason = "an accepted construction installs its value"
)]
pub fn with_constructed_model_value<T, S, R>(
    context: &SourceContext<'_>,
    source: &S,
    visitor: impl FnOnce(&T::Value) -> R,
) -> Result<ControlFlow<(), R>, ModelProjectionError<T::Error>>
where
    T: SourceConstruction,
    S: SourceValue + ?Sized,
{
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<ConstructionCapacity<'_>>(),
            size_of::<ConstructionContext<'_, '_, '_>>(),
            size_of::<Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>>(),
            size_of::<crate::ScratchGrant<'_>>(),
            size_of::<Option<T::Value>>(),
            size_of::<Result<Projection, ModelProjectionError<T::Error>>>(),
            size_of::<Result<ControlFlow<(), R>, ModelProjectionError<T::Error>>>(),
        ],
    )
    .map_err(crate::traversal::root_scope::record_located)?;
    let frame = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame?;
    let capacity = ConstructionCapacity::default();
    let mut destination = None;
    let authority = ConstructionContext {
        context,
        capacity: Some(&capacity),
    };
    if construct_model_value_into_context::<T, S>(authority, source, &mut destination)?
        == Projection::Stopped
    {
        return Ok(ControlFlow::Break(()));
    }
    if context.checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let value = destination
        .as_ref()
        .expect("accepted construction owns its value");
    Ok(ControlFlow::Continue(visitor(value)))
}

/// Constructs into a caller-owned empty destination under the original source account.
///
/// The caller admits and retains the destination, call arguments and returned result. A value
/// written by the model is tentative until its enclosing source protocol and cleanup complete.
/// An occupied destination keeps its existing value.
///
/// # Errors
/// Original source, construction or admission failure, or an occupied destination.
pub fn construct_model_value_into<T: SourceConstruction, S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
    destination: &mut Option<T::Value>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    construct_model_value_into_context::<T, S>(
        ConstructionContext {
            context,
            capacity: None,
        },
        source,
        destination,
    )
}

/// Constructs a child into its caller's preadmitted destination and preserves its capacity receiver.
///
/// # Errors
/// Original construction, admission or occupied destination refusal.
pub fn construct_model_value_into_context<T: SourceConstruction, S: SourceValue + ?Sized>(
    authority: ConstructionContext<'_, '_, '_>,
    source: &S,
    destination: &mut Option<T::Value>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    let ControlFlow::Continue(local) =
        prepare_destination::<T>(authority.context(), destination.as_ref())?
    else {
        return Ok(Projection::Stopped);
    };
    construct_prepared_into::<T, S>(authority, source, destination, local)
}

fn prepare_destination<T: SourceConstruction>(
    context: &SourceContext<'_>,
    destination: Option<&T::Value>,
) -> Result<ControlFlow<(), bool>, ModelProjectionError<T::Error>> {
    if crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if destination.is_some() {
        return Err(crate::traversal::root_scope::record_located(
            crate::ProjectionError::ConstructionDestinationOccupied,
        )
        .into());
    }
    Ok(match context.local_source_checkpoint()? {
        Some(ControlFlow::Continue(())) => ControlFlow::Continue(true),
        Some(ControlFlow::Break(())) => ControlFlow::Break(()),
        None => ControlFlow::Continue(false),
    })
}

fn construct_prepared_into<T: SourceConstruction, S: SourceValue + ?Sized>(
    authority: ConstructionContext<'_, '_, '_>,
    source: &S,
    destination: &mut Option<T::Value>,
    local: bool,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    let context = authority.context();
    let mut capture = None;
    let mut pending = PendingConstruction::new(authority, destination);
    if !local {
        let result = construct_value_in_context::<T, S>(authority, source)?;
        return match result {
            ControlFlow::Continue(value) => {
                *pending.destination = Some(value);
                pending.accepted = true;
                Ok(Projection::Completed)
            }
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        };
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let reporter = construction_reporter_bytes::<T::Error>(authority.capacity.is_some())
        .map_err(crate::traversal::root_scope::record_located)?;
    let contract = replay_contract::<T, S>(context, source);
    let bytes = local_construction_residency::<T, S>(
        reporter,
        contract,
        context.local_scratch_guard_bytes(),
    )
    .and_then(|bytes| {
        crate::checked_workspace_size(
            bytes,
            &[
                size_of::<PendingConstruction<'_, '_, '_, T::Value>>(),
                size_of::<&mut Option<T::Value>>(),
                size_of::<Option<crate::TypedFailureCapture>>(),
                size_of::<Result<ControlFlow<(), Projection>, ModelProjectionError<T::Error>>>(),
            ],
        )
    })
    .map_err(crate::traversal::root_scope::record_located)?;
    let result = context.with_local_scratch(
        bytes,
        || {
            construct_scoped_into::<T, S>(
                capture.insert(crate::TypedFailureCapture::new()),
                authority,
                source,
                contract,
                None,
                construct_locally::<T, S>,
                &mut *pending.destination,
            )
        },
        ModelProjectionError::from,
    )?;
    let projected = result.continue_value().unwrap_or(Projection::Stopped);
    pending.accepted = projected == Projection::Completed;
    Ok(projected)
}

/// Bytes of the local frame that constructs one indexed member.
///
/// `measured` holds the reporter, the construction and the authority as the caller sized them, then the guard of the
/// account.
fn member_entrance_bytes<T: SourceConstruction, Field: Error + 'static>(
    contract: SourceContract,
    [report, construct, authority, guard]: [usize; 4],
) -> Result<u64, crate::ProjectionError> {
    local_entrance_bytes(contract).and_then(|base| {
        crate::checked_workspace_size(
            base,
            &[
                report,
                construct,
                authority,
                size_of::<crate::ModelOperation<'_, '_, '_, ModelProjectionError<T::Error>>>(),
                size_of::<
                    super::model_operation::ConstructionReporter<
                        '_,
                        '_,
                        ModelProjectionError<T::Error>,
                    >,
                >(),
                size_of::<PendingConstruction<'_, '_, '_, T::Value>>(),
                size_of::<ConstructState<'_, '_, '_, T::Value, T::Error>>(),
                size_of::<(
                    &crate::SourceOccurrence<'_>,
                    SourceContract,
                    usize,
                    fn(ModelProjectionError<T::Error>) -> Field,
                )>(),
                size_of::<Result<Projection, ModelProjectionError<T::Error>>>(),
                size_of::<Option<Result<Projection, crate::traversal::root_scope::Located>>>(),
                size_of::<Result<ControlFlow<(), Projection>, crate::traversal::root_scope::Located>>(),
                guard,
            ],
        )
    })
}

/// Constructs an indexed field into its owning model's destination.
///
/// A checked enclosing model receives the original typed member failure before
/// the child frame is released. Protocol faults stay with the indexed walker.
///
/// # Errors
/// Original member refusal when the walker owns its selection, including when
/// the enclosing model has no reporting authority.
#[doc(hidden)]
pub fn construct_model_member_into<T: SourceConstruction, Field: Error + 'static>(
    parent: &crate::ModelOperation<'_, '_, '_, crate::ObjectModelError<Field>>,
    source: &crate::SourceOccurrence<'_>,
    destination: &mut Option<T::Value>,
    map_field: fn(ModelProjectionError<T::Error>) -> Field,
) -> Result<Projection, Field> {
    // The checked parent owns model errors. Only the walker's protocol fault
    // can leave this frame as an error value.
    let authority = parent.construction_context();
    let context = authority.context();
    let ControlFlow::Continue(local) =
        prepare_destination::<T>(context, destination.as_ref()).map_err(map_field)?
    else {
        return Ok(Projection::Stopped);
    };
    let (true, Some(index), Some(parent_reporter)) = (
        local,
        crate::traversal::root_scope::active_occurrence_index(),
        parent.reporter(),
    ) else {
        return construct_prepared_into::<T, _>(authority, source, destination, local)
            .map_err(map_field);
    };

    let report = |construct: &mut dyn FnMut() -> ModelProjectionError<T::Error>| {
        if crate::traversal::root_scope::pending_located().is_none() {
            parent_reporter(&mut || {
                crate::CollectionSourceError::Element {
                    index,
                    source: map_field(construct()),
                }
                .into()
            });
        }
    };
    let contract = replay_contract::<T, _>(context, source);
    let mut pending = PendingConstruction::new(authority, destination);
    let construct = || {
        crate::ModelOperation::with_construction_reporter(authority, &report, |operation| {
            let mut state = ConstructState {
                operation,
                constructed: &mut *pending.destination,
            };
            let result = route_construction_locally::<T, _>(
                context,
                source,
                contract,
                None,
                &mut |entrance| match construct_entry::<T>(&mut state, entrance) {
                    Ok(projected) => projected.into(),
                    Err(error) => {
                        let _ = operation.fail(error);
                        ControlFlow::Break(())
                    }
                },
            );
            // The walker classifies the original fault at its own ordinal.
            if let Some(fault) = crate::traversal::root_scope::pending_located() {
                drop(state.constructed.take());
                return Err(fault);
            }
            let failure = match result {
                Ok(Projection::Completed) if state.constructed.is_some() => {
                    return Ok(Projection::Completed);
                }
                Ok(Projection::Completed) => ModelProjectionError::Protocol {
                    source: crate::ProjectionError::ZeroRoot,
                },
                Ok(Projection::Stopped) => {
                    drop(state.constructed.take());
                    return Ok(Projection::Stopped);
                }
                Err(source) => source,
            };
            let _ = operation.fail(failure);
            drop(state.constructed.take());
            Ok(Projection::Stopped)
        })
    };
    let measured = [
        size_of_val(&report),
        size_of_val(&construct),
        size_of_val(&authority),
        context.local_scratch_guard_bytes(),
    ];
    let bytes = member_entrance_bytes::<T, Field>(contract, measured)
        .map_err(|source| map_field(crate::traversal::root_scope::record_located(source).into()))?;
    let projected = context
        .with_local_scratch(
            bytes,
            construct,
            crate::traversal::root_scope::record_located,
        )
        .map_err(|fault| map_field(fault.into()))?;
    let projected = projected.continue_value().unwrap_or(Projection::Stopped);
    pending.accepted = projected == Projection::Completed;
    Ok(projected)
}

struct PendingConstruction<'call, 'account, 'capacity, Value> {
    destination: &'call mut Option<Value>,
    capacity: Option<&'capacity ConstructionCapacity<'account>>,
    mark: usize,
    accepted: bool,
}

impl<'call, 'account, 'capacity, Value> PendingConstruction<'call, 'account, 'capacity, Value> {
    fn new(
        authority: ConstructionContext<'_, 'account, 'capacity>,
        destination: &'call mut Option<Value>,
    ) -> Self {
        Self {
            destination,
            capacity: authority.capacity,
            mark: authority.capacity.map_or(0, ConstructionCapacity::mark),
            accepted: false,
        }
    }
}

impl<Value> Drop for PendingConstruction<'_, '_, '_, Value> {
    fn drop(&mut self) {
        if !self.accepted {
            drop(self.destination.take());
            if let Some(capacity) = self.capacity {
                capacity.retire_after(self.mark);
            }
        }
    }
}

fn local_construction_bytes<T: SourceConstruction, S: SourceValue + ?Sized>(
    reporter_bytes: u64,
    contract: SourceContract,
    guard_bytes: usize,
) -> Result<u64, crate::ProjectionError> {
    let bytes = local_construction_residency::<T, S>(reporter_bytes, contract, guard_bytes)?;
    crate::checked_workspace_size(
        bytes,
        &[
            size_of::<Option<crate::TypedFailureCapture>>(),
            size_of::<Option<T::Value>>(),
            size_of::<Result<ControlFlow<(), T::Value>, ModelProjectionError<T::Error>>>(),
        ],
    )
}

fn local_construction_residency<T: SourceConstruction, S: SourceValue + ?Sized>(
    reporter_bytes: u64,
    contract: SourceContract,
    guard_bytes: usize,
) -> Result<u64, crate::ProjectionError> {
    let entrance_bytes = local_entrance_bytes(contract)?;
    // The reporter reservation already includes the live failure selection.
    // The entry point owns its capture together with its actual destination.
    let base = crate::checked_workspace_size(
        reporter_bytes,
        &[
            size_of::<ConstructState<'_, '_, '_, T::Value, T::Error>>(),
            size_of::<(
                ConstructionContext<'_, '_, '_>,
                &S,
                SourceContract,
                Option<BufferedConsumption>,
            )>(),
            size_of::<ConstructionRoute<T, S>>(),
            size_of::<Result<Projection, ModelProjectionError<T::Error>>>(),
            guard_bytes,
        ],
    )?;
    base.checked_add(entrance_bytes)
        .ok_or(crate::ProjectionError::WorkspaceSizeOverflow)
}

fn local_entrance_bytes(contract: SourceContract) -> Result<u64, crate::ProjectionError> {
    match contract {
        crate::SourceContract::Direct => crate::checked_workspace_size(
            0,
            &[
                size_of::<crate::SourceNode<'_>>(),
                size_of::<Result<Option<Projection>, crate::ProjectionError>>(),
            ],
        ),
        crate::SourceContract::Staged => {
            crate::source::staged::caller_support_bytes().and_then(|bytes| {
                crate::checked_workspace_size(
                    bytes,
                    &[
                        size_of::<crate::StagedSource<'_>>(),
                        size_of::<Result<Projection, crate::ProjectionError>>(),
                    ],
                )
            })
        }
        crate::SourceContract::Buffered => crate::checked_workspace_size(
            0,
            &[
                size_of::<crate::BufferedSource<'_>>(),
                size_of::<Result<Projection, crate::BufferedSourceError>>(),
            ],
        ),
    }
}

type ConstructionSelection<Domain> =
    RefCell<Option<crate::SelectedFailure<ModelProjectionError<Domain>>>>;
type ConstructionRoute<T, S> =
    fn(
        &crate::TypedFailureCapture,
        &ConstructionSelection<<T as SourceModel>::Error>,
        &SourceContext<'_>,
        &S,
        SourceContract,
        Option<BufferedConsumption>,
        ConstructState<'_, '_, '_, <T as SourceConstruction>::Value, <T as SourceModel>::Error>,
    ) -> Result<Projection, ModelProjectionError<<T as SourceModel>::Error>>;

struct ConstructState<'call, 'account, 'reporter, Value, Domain: Error + 'static> {
    operation:
        &'call crate::ModelOperation<'call, 'account, 'reporter, ModelProjectionError<Domain>>,
    constructed: &'call mut Option<Value>,
}

struct ConstructInvocation<'call, 'account, 'capacity, S: SourceValue + ?Sized> {
    authority: ConstructionContext<'call, 'account, 'capacity>,
    source: &'call S,
    consumption: Option<BufferedConsumption>,
    frame: crate::ScratchGrant<'account>,
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "the callback that receives this value owns it"
)]
fn construct_entry<T: SourceConstruction>(
    state: &mut ConstructState<'_, '_, '_, T::Value, T::Error>,
    entrance: ModelEntrance<'_, '_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    match match entrance {
        ModelEntrance::Direct(node) => {
            // TODO: Admit the child mapper and returned-value handoff before construction.
            state.operation.with_child(
                |source| ModelProjectionError::Domain { source },
                |child| T::construct_direct(child, node),
            )
        }
        ModelEntrance::Staged(prepared) => T::construct_staged(state.operation, prepared),
        ModelEntrance::Acquired(acquired) => T::construct_acquired(state.operation, acquired),
    }? {
        ControlFlow::Continue(value) => {
            *state.constructed = Some(value);
            Ok(Projection::Completed)
        }
        ControlFlow::Break(()) => Ok(Projection::Stopped),
    }
}

fn construct_scoped<T: SourceConstruction, S: SourceValue + ?Sized>(
    capture: &crate::TypedFailureCapture,
    invocation: ConstructInvocation<'_, '_, '_, S>,
) -> Result<ControlFlow<(), T::Value>, ModelProjectionError<T::Error>> {
    let outcome = construct_scoped_value::<T, S>(
        capture,
        invocation.authority,
        invocation.source,
        T::SOURCE_CONTRACT,
        invocation.consumption,
        construct_with_entrance::<T, S>,
    );
    drop(invocation.frame);
    if outcome.is_ok() && crate::model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    outcome
}

#[expect(
    clippy::expect_used,
    reason = "a completed construction installs its value"
)]
fn construct_scoped_value<T: SourceConstruction, S: SourceValue + ?Sized>(
    capture: &crate::TypedFailureCapture,
    authority: ConstructionContext<'_, '_, '_>,
    source: &S,
    contract: SourceContract,
    consumption: Option<BufferedConsumption>,
    route: ConstructionRoute<T, S>,
) -> Result<ControlFlow<(), T::Value>, ModelProjectionError<T::Error>> {
    let mut constructed = None;
    match construct_scoped_into::<T, S>(
        capture,
        authority,
        source,
        contract,
        consumption,
        route,
        &mut constructed,
    )? {
        Projection::Completed => Ok(ControlFlow::Continue(
            constructed.expect("the completed construction installed a value"),
        )),
        Projection::Stopped => Ok(ControlFlow::Break(())),
    }
}

fn construct_scoped_into<T: SourceConstruction, S: SourceValue + ?Sized>(
    capture: &crate::TypedFailureCapture,
    authority: ConstructionContext<'_, '_, '_>,
    source: &S,
    contract: SourceContract,
    consumption: Option<BufferedConsumption>,
    route: ConstructionRoute<T, S>,
    constructed: &mut Option<T::Value>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    let selected = RefCell::new(None);
    let selection = &selected;
    let reporter = move |construct: &mut dyn FnMut() -> ModelProjectionError<T::Error>| {
        crate::select_failure(capture, selection, construct);
    };
    let projected =
        crate::ModelOperation::with_construction_reporter(authority, &reporter, |operation| {
            route(
                capture,
                &selected,
                authority.context(),
                source,
                contract,
                consumption,
                ConstructState {
                    operation,
                    constructed: &mut *constructed,
                },
            )
        });
    let projected = match projected {
        Ok(projected) => Some(projected),
        Err(source) => {
            crate::select_failure(capture, &selected, || source);
            None
        }
    };
    if matches!(projected, Some(Projection::Completed)) && constructed.is_none() {
        crate::select_failure(capture, &selected, || ModelProjectionError::Protocol {
            source: crate::ProjectionError::ZeroRoot,
        });
    }
    let selected = selected.borrow_mut().take();
    match selected {
        Some(crate::SelectedFailure::Failure(source)) => {
            drop(constructed.take());
            Err(source)
        }
        Some(crate::SelectedFailure::Source(source)) => {
            drop(constructed.take());
            Err(source.map_domain(|never| match never {}))
        }
        None if capture.owns_stop() => {
            drop(constructed.take());
            Err(ModelProjectionError::Protocol {
                source: crate::ProjectionError::UnreportedTypedFailure,
            })
        }
        None if projected == Some(Projection::Completed) => Ok(Projection::Completed),
        None => {
            drop(constructed.take());
            Ok(Projection::Stopped)
        }
    }
}

fn construct_with_entrance<T: SourceConstruction, S: SourceValue + ?Sized>(
    _: &crate::TypedFailureCapture,
    _: &ConstructionSelection<T::Error>,
    context: &SourceContext<'_>,
    source: &S,
    _: SourceContract,
    consumption: Option<BufferedConsumption>,
    state: ConstructState<'_, '_, '_, T::Value, T::Error>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    route_model_entrance::<T, S, _>(context, source, consumption, construct_entry::<T>, state)
}

fn construct_locally<T: SourceConstruction, S: SourceValue + ?Sized>(
    capture: &crate::TypedFailureCapture,
    selected: &ConstructionSelection<T::Error>,
    context: &SourceContext<'_>,
    source: &S,
    contract: SourceContract,
    consumption: Option<BufferedConsumption>,
    mut state: ConstructState<'_, '_, '_, T::Value, T::Error>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    route_construction_locally::<T, S>(context, source, contract, consumption, &mut |entrance| {
        match construct_entry::<T>(&mut state, entrance) {
            Ok(projected) => projected.into(),
            Err(source) => {
                crate::select_failure(capture, selected, || source);
                ControlFlow::Break(())
            }
        }
    })
}

fn route_construction_locally<T: SourceConstruction, S: SourceValue + ?Sized>(
    context: &SourceContext<'_>,
    source: &S,
    contract: SourceContract,
    consumption: Option<BufferedConsumption>,
    deliver: &mut impl FnMut(ModelEntrance<'_, '_>) -> ControlFlow<()>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    match contract {
        crate::SourceContract::Direct => {
            crate::try_project_local_source(context, source, &mut |node| {
                deliver(ModelEntrance::Direct(node))
            })
            .and_then(|projected| projected.ok_or(crate::ProjectionError::MissingScratchCheckpoint))
            .map_err(ModelProjectionError::from)
        }
        crate::SourceContract::Staged => {
            crate::source::staged::stage_source_in(context, source, &mut |staged| {
                deliver(ModelEntrance::Staged(staged))
            })
            .map_err(ModelProjectionError::from)
        }
        crate::SourceContract::Buffered => super::buffered::acquire_source_locally::<S, false>(
            context,
            source,
            consumption,
            &mut |acquired| deliver(ModelEntrance::Acquired(acquired)),
        )
        .map_err(ModelProjectionError::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ReleaseToken, ScratchAccount, ScratchRefusal, SourceNode, SourceScratchReceipt,
        SourceVisitor,
    };
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[derive(Debug)]
    struct LocalAccount(crate::source::test_support::LimitedScratchAccount);

    impl ScratchAccount for LocalAccount {
        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(ControlFlow::Continue(()))
        }

        fn reserve(
            &self,
            count: u64,
            element_size: u64,
        ) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.0.reserve(count, element_size)
        }

        fn release(&self, token: ReleaseToken, count: u64, element_size: u64) {
            self.0.release(token, count, element_size);
        }

        fn admit_entries(&self, count: u64) -> Result<(), ScratchRefusal> {
            self.0.admit_entries(count)
        }
    }

    #[derive(Debug)]
    enum Root {
        Complete,
        Repeat,
        Unwind,
    }

    impl SourceValue for Root {
        fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
            let delivered = visitor(SourceNode::Number("7"));
            match self {
                Self::Complete => delivered,
                Self::Repeat => visitor(SourceNode::Number("8")),
                Self::Unwind => panic!("producer unwinds after its first root"),
            }
        }
    }

    #[test]
    fn constructed_destination_accepts_only_the_completed_original_protocol() {
        let account = LocalAccount(crate::source::test_support::LimitedScratchAccount::new(
            u64::MAX,
        ));
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();

        let mut destination = None;
        let rejected =
            construct_model_value_into::<u32, _>(&context, &Root::Repeat, &mut destination);
        assert!(
            matches!(
                rejected,
                Err(ModelProjectionError::Protocol {
                    source: crate::ProjectionError::RepeatedRoot
                })
            ),
            "{rejected:?}"
        );
        assert_eq!(destination, None);
        assert_eq!(account.0.retained(), 32);

        let unwind = catch_unwind(AssertUnwindSafe(|| {
            let _ = construct_model_value_into::<u32, _>(&context, &Root::Unwind, &mut destination);
        }));
        assert!(unwind.is_err());
        assert_eq!(destination, None);
        assert_eq!(account.0.retained(), 32);

        assert!(matches!(
            construct_model_value_into::<u32, _>(&context, &Root::Complete, &mut destination),
            Ok(Projection::Completed)
        ));
        assert_eq!(destination, Some(7));
        assert!(matches!(
            construct_model_value_into::<u32, _>(&context, &Root::Complete, &mut destination),
            Err(ModelProjectionError::Protocol {
                source: crate::ProjectionError::ConstructionDestinationOccupied
            })
        ));
        assert_eq!(destination, Some(7));
        assert_eq!(account.0.retained(), 32);
        drop(sibling);
        assert_eq!(account.0.retained(), 0);
    }
}
