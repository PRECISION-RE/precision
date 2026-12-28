use crate::source::value_consumer::ValueConsumer;
use std::error::Error;
use std::ops::ControlFlow;

use super::{ModelProjectionError, ModelVisitError, SourceModel, SourceValue};
use crate::{BufferedSource, Projection, SourceContext, SourceNode, WireValue};

mod bootstrap;
mod frame;
mod local;
mod local_acquisition;
pub use bootstrap::{AcquiredModelVisit, DirectModelVisit, ModelVisitBootstrap, ValueModelVisit};
use frame::ModelVisitFrame;
pub use local::BufferedText;
pub use local::{
    LocalModelAction, try_project_local_acquired_model_source, try_project_local_model_action,
    try_project_local_model_source,
};
pub(super) use local::{
    project_local_buffered_model_source, project_local_model_with_setup,
    try_project_local_model_source_with_setup,
};
pub(super) use local_acquisition::try_project_local_model_value_with_setup;
pub(super) use local_acquisition::try_project_reported_direct_value;
pub use local_acquisition::{
    try_project_local_acquired_model_value, try_project_local_model_value,
    try_project_local_model_value_with_buffered_text,
};

/// Caller custody for direct checked model-visit preparation.
///
/// # Errors
/// The required workspace size cannot be represented.
pub fn direct_model_visit_factory_bytes<T: SourceModel, V: Error + 'static>()
-> Result<u64, crate::ProjectionError> {
    ModelVisitBootstrap::<T, V, SourceNode<'_>, DirectModelVisit>::factory_bytes()
}

/// Caller custody for acquired checked model-visit preparation.
///
/// # Errors
/// The required workspace size cannot be represented.
pub fn acquired_model_visit_factory_bytes<T: SourceModel, V: Error + 'static>()
-> Result<u64, crate::ProjectionError> {
    ModelVisitBootstrap::<T, V, BufferedSource<'_>, AcquiredModelVisit>::factory_bytes()
}

/// Caller custody for replayable checked model-visit preparation.
///
/// # Errors
/// The required workspace size cannot be represented.
pub fn value_model_visit_factory_bytes<
    T: SourceModel,
    S: SourceValue + ?Sized,
    V: Error + 'static,
>(
    _: &S,
) -> Result<u64, crate::ProjectionError> {
    ModelVisitBootstrap::<T, V, &S, ValueModelVisit>::factory_bytes()
}

/// A visit prepared on the original account, a stop, or the refusal of its preparation.
type PreparedVisit<'context, 'account, T, V, Entrance, Kind> = Result<
    ControlFlow<(), ModelVisitBootstrap<'context, 'account, T, V, Entrance, Kind>>,
    ModelVisitError<<T as SourceModel>::Error, V>,
>;

/// Prepares the original account for one direct checked model visit.
/// A governed caller owns the factory attempt and result handoff.
///
/// # Errors
/// Original account or scoped projection refusal.
pub fn prepare_direct_model_visit<
    'context,
    'account,
    'source,
    T: SourceModel,
    V: Error + 'static,
>(
    context: &'context SourceContext<'account>,
) -> PreparedVisit<'context, 'account, T, V, SourceNode<'source>, DirectModelVisit> {
    ModelVisitBootstrap::new(context)
}

/// Prepares the original account for one acquired checked model visit.
/// A governed caller owns the factory attempt and result handoff.
///
/// # Errors
/// Original account or scoped projection refusal.
pub fn prepare_acquired_model_visit<
    'context,
    'account,
    'source,
    T: SourceModel,
    V: Error + 'static,
>(
    context: &'context SourceContext<'account>,
) -> PreparedVisit<'context, 'account, T, V, BufferedSource<'source>, AcquiredModelVisit> {
    ModelVisitBootstrap::new(context)
}

/// Prepares the original account for one replayable checked model visit.
/// A governed caller owns the factory attempt and result handoff.
///
/// # Errors
/// Original account or scoped projection refusal.
pub fn prepare_value_model_visit<
    'context,
    'account,
    'source,
    T: SourceModel,
    S: SourceValue + ?Sized,
    V: Error + 'static,
>(
    context: &'context SourceContext<'account>,
) -> PreparedVisit<'context, 'account, T, V, &'source S, ValueModelVisit> {
    ModelVisitBootstrap::new(context)
}

/// Checks one explicit direct model entrance while preserving fallible consumer chronology.
/// The governed caller owns the returned result through transfer.
///
/// Borrowed normalized values cannot escape the consumer.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{
///     SourceContext, SourceNode, prepare_direct_model_visit, try_project_model_source,
/// };
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape() {
///     let context = SourceContext::refusing();
///     let Ok(ControlFlow::Continue(bootstrap)) =
///         prepare_direct_model_visit::<u8, Infallible>(&context) else { return };
///     let mut retained = None;
///     let _ = try_project_model_source::<u8, Infallible>(
///         bootstrap, SourceNode::Number("7"), &mut |value| {
///             retained = Some(value);
///             Ok(ControlFlow::Continue(()))
///         },
///     );
/// }
/// ```
///
/// # Errors
/// Original workspace, caller, direct-model, schema or projection refusal.
pub fn try_project_model_source<'source, T, V>(
    bootstrap: ModelVisitBootstrap<'_, '_, T, V, SourceNode<'source>, DirectModelVisit>,
    source: SourceNode<'source>,
    consumer: ValueConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    V: Error + 'static,
{
    checked_model_visit(
        bootstrap.into_core(),
        source,
        direct_operation::<T>,
        consumer,
    )
}

/// Checks a direct model and lets its consumer select a failure before releasing
/// temporary source state.
///
/// The visitor may report the original typed failure while its own values
/// and grants are still live. The checked visit retains it through producer
/// teardown and returns it through the usual visitor error.
///
/// # Errors
/// Original workspace, visitor, direct-model, schema or projection refusal.
pub fn try_project_model_source_with_reporting<'source, T, V>(
    bootstrap: ModelVisitBootstrap<'_, '_, T, V, SourceNode<'source>, DirectModelVisit>,
    source: SourceNode<'source>,
    consumer: &mut ModelVisitConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    V: Error + 'static,
{
    checked_model_visit(
        bootstrap.into_core(),
        source,
        direct_operation::<T>,
        consumer,
    )
}

/// A normalized model consumer that reports a failure during its visit.
pub type ModelVisitConsumer<'visitor, V> =
    dyn FnMut(&dyn WireValue, &mut ModelVisitReporter<'_, V>) -> ControlFlow<()> + 'visitor;

/// Borrows the checked visit's original failure destinations during delivery.
pub struct ModelVisitReporter<'visit, V> {
    failure: &'visit mut Option<V>,
    earlier_projection: &'visit mut Option<crate::traversal::root_scope::Located>,
    capture: &'visit crate::TypedFailureCapture,
}

impl<V> std::fmt::Debug for ModelVisitReporter<'_, V> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModelVisitReporter")
            .finish_non_exhaustive()
    }
}

impl<V> ModelVisitReporter<'_, V> {
    /// Selects the original cause before the consumer releases its resources.
    pub fn report(&mut self, source: V) -> ControlFlow<()> {
        match self.capture.capture_located() {
            Ok(true) => *self.failure = Some(source),
            Ok(false) => {}
            Err(source) => *self.earlier_projection = Some(source),
        }
        ControlFlow::Break(())
    }
}

/// Checks model delivery and preserves the first caller or scoped projection cause.
/// The governed caller owns the returned result through transfer.
///
/// # Errors
/// Original workspace, caller, model, acquisition or projection refusal.
pub fn try_project_model_value<'source, T, S, V>(
    bootstrap: ModelVisitBootstrap<'_, '_, T, V, &'source S, ValueModelVisit>,
    source: &'source S,
    consumer: ValueConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    S: SourceValue + ?Sized,
    V: Error + 'static,
{
    checked_model_visit(
        bootstrap.into_core(),
        source,
        value_operation::<T, S>,
        consumer,
    )
}

/// Checks one acquired model and preserves fallible consumer chronology through producer return.
/// The governed caller owns the returned result through transfer.
///
/// Borrowed normalized values cannot escape the consumer.
///
/// ```compile_fail,E0521
/// use precision_wire_model::{
///     Buffered, BufferedSource, SourceContext, prepare_acquired_model_visit,
///     try_project_model_acquired_source,
/// };
/// use std::{convert::Infallible, ops::ControlFlow};
/// fn escape(source: BufferedSource<'_>) {
///     let mut retained = None;
///     let context = SourceContext::refusing();
///     let Ok(ControlFlow::Continue(bootstrap)) =
///         prepare_acquired_model_visit::<Buffered<u8>, Infallible>(&context) else { return };
///     let _ = try_project_model_acquired_source::<Buffered<u8>, Infallible>(
///         bootstrap, source, &mut |value| {
///             retained = Some(value);
///             Ok(ControlFlow::Continue(()))
///         },
///     );
/// }
/// ```
///
/// # Errors
/// Original workspace, caller, acquired model, capability or projection refusal.
pub fn try_project_model_acquired_source<'source, T, V>(
    bootstrap: ModelVisitBootstrap<'_, '_, T, V, BufferedSource<'source>, AcquiredModelVisit>,
    source: BufferedSource<'source>,
    consumer: ValueConsumer<'_, V>,
) -> Result<Projection, ModelVisitError<T::Error, V>>
where
    T: SourceModel,
    V: Error + 'static,
{
    checked_model_visit(
        bootstrap.into_core(),
        source,
        acquired_operation::<T>,
        consumer,
    )
}

fn direct_operation<'account, T: SourceModel>(
    context: &SourceContext<'account>,
    source: SourceNode<'_>,
    visitor: &mut super::ModelVisitor<'_>,
    capture: &crate::TypedFailureCapture,
    setup: crate::ScratchGrant<'account>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    super::model_source_value::project_model_entrance::<T>(
        context,
        capture,
        super::ModelEntrance::Direct(source),
        visitor,
        Some(setup),
    )
}

fn acquired_operation<'account, T: SourceModel>(
    context: &SourceContext<'account>,
    source: BufferedSource<'_>,
    visitor: &mut super::ModelVisitor<'_>,
    capture: &crate::TypedFailureCapture,
    setup: crate::ScratchGrant<'account>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    super::model_source_value::project_model_entrance::<T>(
        context,
        capture,
        super::ModelEntrance::Acquired(source),
        visitor,
        Some(setup),
    )
}

fn value_operation<'account, T: SourceModel, S: SourceValue + ?Sized>(
    context: &SourceContext<'account>,
    source: &S,
    visitor: &mut super::ModelVisitor<'_>,
    _: &crate::TypedFailureCapture,
    setup: crate::ScratchGrant<'account>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    super::model_source_value::project_model_value_with_setup::<T, S>(
        context,
        source,
        visitor,
        Some(setup),
    )
}

trait DeliverModel<V> {
    fn deliver(
        &mut self,
        value: &dyn WireValue,
        reporter: &mut ModelVisitReporter<'_, V>,
    ) -> ControlFlow<()>;
}

impl<V> DeliverModel<V> for dyn FnMut(&dyn WireValue) -> Result<ControlFlow<()>, V> + '_ {
    fn deliver(
        &mut self,
        value: &dyn WireValue,
        reporter: &mut ModelVisitReporter<'_, V>,
    ) -> ControlFlow<()> {
        match self(value) {
            Ok(flow) => flow,
            Err(source) => reporter.report(source),
        }
    }
}

impl<V> DeliverModel<V> for ModelVisitConsumer<'_, V> {
    fn deliver(
        &mut self,
        value: &dyn WireValue,
        reporter: &mut ModelVisitReporter<'_, V>,
    ) -> ControlFlow<()> {
        self(value, reporter)
    }
}

type VisitCallbackState<'state, V, Consumer> = (
    &'state mut Option<V>,
    &'state mut Option<crate::traversal::root_scope::Located>,
    &'state crate::TypedFailureCapture,
    &'state mut Consumer,
);

fn visit_callback<'state, V: Error + 'static, Consumer>(
    state: VisitCallbackState<'state, V, Consumer>,
) -> impl FnMut(&dyn WireValue) -> ControlFlow<()> + 'state
where
    Consumer: ?Sized + DeliverModel<V> + 'state,
{
    let (failure, earlier_projection, capture, consumer) = state;
    let mut reporter = ModelVisitReporter {
        failure,
        earlier_projection,
        capture,
    };
    move |value| {
        let delivered = consumer.deliver(value, &mut reporter);
        if reporter.capture.owns_stop() || reporter.earlier_projection.is_some() {
            ControlFlow::Break(())
        } else {
            delivered
        }
    }
}

fn callback_sizes<'state, V: 'state, Consumer: ?Sized + 'state, Callback, Constructor>(
    _: Constructor,
) -> Result<(u64, u64), crate::ProjectionError>
where
    Constructor: FnOnce(VisitCallbackState<'state, V, Consumer>) -> Callback,
{
    let resident = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Callback>(),
                size_of::<Result<ControlFlow<()>, V>>(),
                size_of::<ControlFlow<()>>(),
                size_of::<crate::ScratchGrant<'_>>(),
            ],
        )
    }?;
    let setup = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<VisitCallbackState<'state, V, Consumer>>(),
                size_of::<VisitCallbackState<'state, V, Consumer>>(),
                size_of::<fn(VisitCallbackState<'state, V, Consumer>) -> Callback>(),
                size_of::<Callback>(),
            ],
        )
    }?;
    Ok((resident, setup))
}

fn reserve_callback<'account>(
    context: &SourceContext<'account>,
    bytes: u64,
) -> Result<ControlFlow<(), crate::ScratchGrant<'account>>, crate::traversal::root_scope::Located> {
    let grant = context
        .reserve(1, bytes)
        .map_err(|source| crate::traversal::root_scope::record_located(source.into()));
    if crate::traversal::projection_checkpoint_located()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(grant?))
}

fn callback_support_bytes() -> Result<u64, crate::ProjectionError> {
    const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<Result<(u64, u64), crate::ProjectionError>>(),
                size_of::<(u64, u64)>(),
                size_of::<u64>(),
                size_of::<u64>(),
                size_of::<
                    Result<
                        ControlFlow<(), crate::ScratchGrant<'_>>,
                        crate::traversal::root_scope::Located,
                    >,
                >(),
                size_of::<
                    Result<
                        ControlFlow<(), crate::ScratchGrant<'_>>,
                        crate::traversal::root_scope::Located,
                    >,
                >(),
                size_of::<Result<crate::ScratchGrant<'_>, crate::ScratchRefusal>>(),
                size_of::<Result<crate::ScratchGrant<'_>, crate::traversal::root_scope::Located>>(),
                size_of::<crate::ScratchGrant<'_>>(),
                size_of::<crate::ScratchGrant<'_>>(),
                size_of::<crate::ScratchGrant<'_>>(),
            ],
        )
    }
}

/// One checked visit of a model, under the grant its caller admitted.
type VisitOperation<State, D> = for<'account> fn(
    &SourceContext<'account>,
    State,
    &mut super::ModelVisitor<'_>,
    &crate::TypedFailureCapture,
    crate::ScratchGrant<'account>,
) -> Result<Projection, ModelProjectionError<D>>;

/// Bytes of the operation and its state while the consumer's callback is built.
///
/// `constructor` is the size of the callback's constructor, as the caller sized it.
fn operation_setup_bytes<D: Error + 'static, State>(
    constructor: usize,
) -> Result<u64, crate::ProjectionError> {
    let operation_bytes = const {
        crate::checked_workspace_size(
            0,
            &[
                size_of::<State>(),
                size_of::<State>(),
                size_of::<
                    for<'account> fn(
                        &SourceContext<'account>,
                        State,
                        &mut super::ModelVisitor<'_>,
                        &crate::TypedFailureCapture,
                        crate::ScratchGrant<'account>,
                    )
                        -> Result<Projection, ModelProjectionError<D>>,
                >(),
                size_of::<crate::ScratchGrant<'_>>(),
            ],
        )
    }?;
    // TODO: Verify the concrete constructor-item handoff under the bootstrap.
    crate::checked_workspace_size(operation_bytes, &[constructor])
}

/// The reply of an operation once the typed failure it captured, if any, is taken into account.
fn settle_typed_failure<D: Error + 'static>(
    projected: Result<Projection, ModelProjectionError<D>>,
    typed_failure: &crate::TypedFailureCapture,
) -> Result<Projection, ModelProjectionError<D>> {
    match projected {
        Err(source) if typed_failure.owns_stop() => Err(source),
        Err(source) => match typed_failure.capture_located() {
            Ok(true) => Err(source),
            Ok(false) => {
                drop(source);
                Ok(Projection::Stopped)
            }
            Err(located) => {
                drop(source);
                Err(located.into())
            }
        },
        success => success,
    }
}

/// A delivered projection once the checkpoint that follows its release has spoken.
fn checkpoint_delivery<D: Error + 'static>(
    projected: Result<Projection, ModelProjectionError<D>>,
    typed_failure: &crate::TypedFailureCapture,
) -> Result<Projection, ModelProjectionError<D>> {
    match projected {
        Ok(projected) if !typed_failure.owns_stop() => {
            match crate::traversal::projection_checkpoint_located() {
                Ok(ControlFlow::Continue(())) => Ok(projected),
                Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
                Err(located) => Err(located.into()),
            }
        }
        settled => settled,
    }
}

fn checked_model_visit<D: Error + 'static, V: Error + 'static, State, Consumer>(
    bootstrap: bootstrap::VisitBootstrapCore<'_, '_>,
    state: State,
    operation: VisitOperation<State, D>,
    consumer: &mut Consumer,
) -> Result<Projection, ModelVisitError<D, V>>
where
    Consumer: ?Sized + DeliverModel<V>,
{
    let context = bootstrap.context;
    if crate::traversal::projection_checkpoint_located()
        .map_err(ModelProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let factory_bytes = ModelVisitFrame::<V>::factory_bytes()
        .map_err(crate::traversal::root_scope::record_located)
        .map_err(ModelProjectionError::from)?;
    let ControlFlow::Continue(factory) =
        reserve_callback(context, factory_bytes).map_err(ModelProjectionError::from)?
    else {
        return Ok(Projection::Stopped);
    };
    let ControlFlow::Continue(mut frame) =
        ModelVisitFrame::<V>::new::<D>(context).map_err(ModelProjectionError::from)?
    else {
        return Ok(Projection::Stopped);
    };
    drop(factory);
    if crate::traversal::projection_checkpoint_located()
        .map_err(ModelProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let operation_bytes =
        operation_setup_bytes::<D, State>(size_of_val(&visit_callback::<V, Consumer>))
            .map_err(crate::traversal::root_scope::record_located)
            .map_err(ModelProjectionError::from)?;
    let ControlFlow::Continue(operation_setup) =
        reserve_callback(context, operation_bytes).map_err(ModelProjectionError::from)?
    else {
        return Ok(Projection::Stopped);
    };
    if bootstrap
        .finish()
        .map_err(ModelProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let callback_support_bytes = callback_support_bytes()
        .map_err(crate::traversal::root_scope::record_located)
        .map_err(ModelProjectionError::from)?;
    let ControlFlow::Continue(callback_support) =
        reserve_callback(context, callback_support_bytes).map_err(ModelProjectionError::from)?
    else {
        return Ok(Projection::Stopped);
    };
    let (resident_bytes, setup_bytes) = callback_sizes(visit_callback::<V, Consumer>)
        .map_err(crate::traversal::root_scope::record_located)
        .map_err(ModelProjectionError::from)?;
    let ControlFlow::Continue(resident) =
        reserve_callback(context, resident_bytes).map_err(ModelProjectionError::from)?
    else {
        return Ok(Projection::Stopped);
    };
    let ControlFlow::Continue(setup) =
        reserve_callback(context, setup_bytes).map_err(ModelProjectionError::from)?
    else {
        return Ok(Projection::Stopped);
    };
    let constructor: fn(_) -> _ = visit_callback::<V, Consumer>;
    let mut callback = constructor((
        &mut frame.failure,
        &mut frame.earlier_projection,
        &frame.typed_failure,
        consumer,
    ));
    drop(setup);
    if crate::traversal::projection_checkpoint_located()
        .map_err(ModelProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    drop(callback_support);
    if crate::traversal::projection_checkpoint_located()
        .map_err(ModelProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let projected = operation(
        context,
        state,
        &mut callback,
        &frame.typed_failure,
        operation_setup,
    );
    drop(callback);
    let projected = settle_typed_failure(projected, &frame.typed_failure);
    drop(resident);
    let projected = checkpoint_delivery(projected, &frame.typed_failure);
    frame.finish(projected)
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, ops::ControlFlow};

    use crate::{
        ModelVisitError, ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext, SourceNode,
        SourceScratchReceipt,
    };

    #[test]
    fn located_producer_fault_survives_displaced_error_drop() {
        use crate::source::test_support::LimitedScratchAccount;
        use crate::traversal::root_scope::record_fault;
        use crate::{
            ModelProjectionError, Projection, ProjectionError, ScratchGrant, TypedFailureCapture,
        };
        use std::{convert::Infallible, fmt, rc::Rc};

        #[derive(Debug)]
        struct Displaced(Rc<Cell<bool>>);

        impl fmt::Display for Displaced {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("producer domain error")
            }
        }

        impl std::error::Error for Displaced {}

        impl Drop for Displaced {
            fn drop(&mut self) {
                self.0.set(matches!(
                    crate::projection_checkpoint(),
                    Err(ProjectionError::ZeroRoot)
                ));
                record_fault(ProjectionError::RepeatedRoot);
            }
        }

        fn fail<'account>(
            _: &SourceContext<'account>,
            dropped: Rc<Cell<bool>>,
            _: &mut crate::source::ModelVisitor<'_>,
            _: &TypedFailureCapture,
            _: ScratchGrant<'account>,
        ) -> Result<Projection, ModelProjectionError<Displaced>> {
            record_fault(ProjectionError::ZeroRoot);
            Err(ModelProjectionError::Domain {
                source: Displaced(dropped),
            })
        }

        type Bootstrap<'context, 'account> = super::ModelVisitBootstrap<
            'context,
            'account,
            u8,
            Infallible,
            Rc<Cell<bool>>,
            super::DirectModelVisit,
        >;
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let factory = context
            .reserve(1, Bootstrap::factory_bytes().unwrap())
            .unwrap();
        let ControlFlow::Continue(bootstrap) = Bootstrap::new(&context).unwrap() else {
            panic!("model visit bootstrap stopped");
        };
        drop(factory);
        let dropped = Rc::new(Cell::new(false));
        let consume: crate::source::value_consumer::ValueConsumer<'_, Infallible> =
            &mut |_| panic!("producer must keep its fault");
        let projected =
            super::checked_model_visit(bootstrap.into_core(), Rc::clone(&dropped), fail, consume);
        assert!(matches!(
            projected,
            Err(ModelVisitError::Model(ModelProjectionError::Protocol {
                source: ProjectionError::ZeroRoot,
            }))
        ));
        assert!(dropped.get());
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn consumer_error_precedes_a_later_callback_grant_release_fault() {
        #[derive(Debug)]
        struct Account<'a> {
            armed: &'a Cell<bool>,
            attempted: &'a Cell<bool>,
            retained: Cell<u64>,
        }
        impl ScratchAccount for Account<'_> {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
                self.retained.set(
                    self.retained
                        .get()
                        .checked_add(bytes)
                        .ok_or(ScratchRefusal)?,
                );
                Ok(SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                self.retained.set(
                    self.retained
                        .get()
                        .checked_sub(count.checked_mul(size).unwrap())
                        .unwrap(),
                );
                if self.armed.get() {
                    self.attempted.set(true);
                    crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        for report_before_release in [false, true] {
            let armed = Cell::new(false);
            let attempted = Cell::new(false);
            let account = Account {
                armed: &armed,
                attempted: &attempted,
                retained: Cell::new(0),
            };
            let context = SourceContext::charged(&account);
            let factory_bytes =
                super::direct_model_visit_factory_bytes::<u8, std::io::Error>().unwrap();
            let factory = context.reserve(1, factory_bytes).unwrap();
            let Ok(ControlFlow::Continue(bootstrap)) =
                super::prepare_direct_model_visit::<u8, std::io::Error>(&context)
            else {
                panic!("model visit bootstrap refused");
            };
            drop(factory);
            let source = SourceNode::Number("7");
            let outcome = if report_before_release {
                super::try_project_model_source_with_reporting::<u8, std::io::Error>(
                    bootstrap,
                    source,
                    &mut |_, reporter| {
                        let consumer_grant = context.reserve(1, 1).unwrap();
                        let outcome =
                            reporter.report(std::io::Error::from(std::io::ErrorKind::InvalidData));
                        armed.set(true);
                        drop(consumer_grant);
                        assert!(
                            attempted.get(),
                            "the consumer's own release must attempt the fault"
                        );
                        outcome
                    },
                )
            } else {
                super::try_project_model_source::<u8, std::io::Error>(
                    bootstrap,
                    source,
                    &mut |_| {
                        armed.set(true);
                        Err(std::io::Error::from(std::io::ErrorKind::InvalidData))
                    },
                )
            };
            assert!(
                matches!(outcome, Err(ModelVisitError::Visitor { source }) if source.kind() == std::io::ErrorKind::InvalidData)
            );
            assert!(attempted.get(), "the later release fault must be attempted");
            assert_eq!(account.retained.get(), 0);
        }
    }

    #[test]
    fn earlier_typed_stop_precedes_consumer_error_and_releases_original_account() {
        use crate::source::test_support::LimitedScratchAccount;

        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let called = Cell::new(false);
        let outcome = crate::with_typed_failure_scope(|earlier| {
            let bytes = super::direct_model_visit_factory_bytes::<u8, std::io::Error>().unwrap();
            let factory = context.reserve(1, bytes).unwrap();
            let Ok(ControlFlow::Continue(bootstrap)) =
                super::prepare_direct_model_visit::<u8, std::io::Error>(&context)
            else {
                panic!("model visit bootstrap refused");
            };
            drop(factory);
            let projected = super::try_project_model_source::<u8, std::io::Error>(
                bootstrap,
                SourceNode::Number("7"),
                &mut |_| {
                    called.set(true);
                    assert_eq!(earlier.capture(), Ok(true));
                    Err(std::io::Error::from(std::io::ErrorKind::InvalidData))
                },
            );
            assert!(matches!(projected, Ok(crate::Projection::Stopped)));
            assert!(called.get(), "the later consumer error must be attempted");
            assert_eq!(account.retained(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(crate::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn callback_support_refusal_precedes_consumer_and_allows_reuse() {
        #[derive(Debug, bon::Builder)]
        struct Account {
            #[builder(default)]
            remaining: Cell<Option<usize>>,
            #[builder(default)]
            refused_size: Cell<Option<u64>>,
            #[builder(default)]
            retained: Cell<u64>,
        }
        impl ScratchAccount for Account {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                if let Some(remaining) = self.remaining.get() {
                    if remaining == 0 {
                        self.refused_size.set(Some(size));
                        self.remaining.set(None);
                        return Err(ScratchRefusal);
                    }
                    self.remaining.set(Some(remaining - 1));
                }
                let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
                self.retained.set(
                    self.retained
                        .get()
                        .checked_add(bytes)
                        .ok_or(ScratchRefusal)?,
                );
                Ok(SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                self.retained.set(
                    self.retained
                        .get()
                        .checked_sub(count.checked_mul(size).unwrap())
                        .unwrap(),
                );
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let bytes = super::direct_model_visit_factory_bytes::<u8, std::io::Error>().unwrap();
        let factory = context.reserve(1, bytes).unwrap();
        let Ok(ControlFlow::Continue(bootstrap)) =
            super::prepare_direct_model_visit::<u8, std::io::Error>(&context)
        else {
            panic!("model visit bootstrap refused");
        };
        drop(factory);
        account.remaining.set(Some(3));
        let result = super::try_project_model_source::<u8, std::io::Error>(
            bootstrap,
            SourceNode::Number("7"),
            &mut |_| panic!("consumer after callback support refusal"),
        );
        assert!(matches!(
            result,
            Err(ModelVisitError::Model(
                crate::ModelProjectionError::Scratch(_)
            ))
        ));
        assert_eq!(
            account.refused_size.get(),
            Some(super::callback_support_bytes().unwrap())
        );
        assert_eq!(account.retained.get(), 1);

        let factory = context.reserve(1, bytes).unwrap();
        let Ok(ControlFlow::Continue(bootstrap)) =
            super::prepare_direct_model_visit::<u8, std::io::Error>(&context)
        else {
            panic!("model visit bootstrap did not recover");
        };
        drop(factory);
        let mut called = false;
        let result = super::try_project_model_source::<u8, std::io::Error>(
            bootstrap,
            SourceNode::Number("7"),
            &mut |_| {
                called = true;
                Ok(ControlFlow::Continue(()))
            },
        );
        assert!(matches!(result, Ok(crate::Projection::Completed)));
        assert!(called);
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }
}
