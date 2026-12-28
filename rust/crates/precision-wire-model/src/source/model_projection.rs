use std::error::Error;
use std::ops::ControlFlow;

use super::model_operation_preparation::ModelOperationPreparation;
use super::model_projection_bootstrap::{
    AcquiredModelSource, BufferedModelSource, DirectModelSource, ModelProjectionBootstrap,
    StagedModelSource,
};
use super::model_protocol_producer::{self, ModelAction};
use super::{ModelProjectionError, ModelVisitor, SourceModel, SourceNode};
use crate::SourceContext;
use crate::traversal::root_protocol::try_root_protocol_from_state_with_transfer;
use crate::{BufferedSource, BufferedSourceError, BufferedSourceModel, Projection, SourceContract};

/// Checks pending caller or located producer failure before outer model admission.
///
/// # Errors
/// Original pending projection failure with its occurrence preserved.
pub fn model_projection_checkpoint<E: Error + 'static>()
-> Result<ControlFlow<()>, ModelProjectionError<E>> {
    crate::traversal::projection_checkpoint_located().map_err(Into::into)
}

fn checked_model_operation<
    'context,
    'account: 'context,
    'consumer: 'context,
    'visitor: 'context,
    S: 'context,
    E: Error + 'static,
>(
    context: &'context SourceContext<'account>,
    preparation: ModelOperationPreparation<'account>,
    source: S,
    operation: ModelAction<S, E>,
    consumer: &'consumer mut ModelVisitor<'visitor>,
) -> Result<Projection, ModelProjectionError<E>> {
    let state = (context, preparation, source, operation, consumer);
    crate::with_typed_failure_state(state, run_checked_model_operation::<S, E>).map_err(|error| {
        match error {
            crate::TypedFailureBoundaryError::Operation(source) => source,
            crate::TypedFailureBoundaryError::Unreported => ModelProjectionError::Protocol {
                source: crate::ProjectionError::UnreportedTypedFailure,
            },
        }
    })
}

fn run_checked_model_operation<
    'context,
    'account: 'context,
    'consumer: 'context,
    'visitor: 'context,
    S: 'context,
    E: Error + 'static,
>(
    capture: &crate::TypedFailureCapture,
    (context, mut preparation, source, operation, consumer): (
        &'context SourceContext<'account>,
        ModelOperationPreparation<'account>,
        S,
        ModelAction<S, E>,
        &'consumer mut ModelVisitor<'visitor>,
    ),
) -> Result<Projection, ModelProjectionError<E>> {
    let bytes = match model_protocol_producer::callback_bytes::<E>() {
        Ok(bytes) => bytes,
        Err(source) => {
            return preparation.finish(Err(crate::traversal::root_scope::record_located(source)));
        }
    };
    let selected = std::cell::RefCell::new(None);
    let setup = preparation.take_setup();
    let outcome = try_root_protocol_from_state_with_transfer(
        context,
        (context, source, operation, consumer, capture, &selected),
        model_protocol_producer::producer::<S, E>,
        bytes,
        setup,
    );
    let outcome = match selected.into_inner() {
        Some(crate::SelectedFailure::Failure(source)) => Ok(Err(source)),
        Some(crate::SelectedFailure::Source(source)) => {
            Ok(Err(source.map_domain(|never| match never {})))
        }
        None => outcome.map(|result| result.map_err(|never| match never {})),
    };
    preparation.finish(outcome)
}

pub(super) fn direct<T: SourceModel>(
    operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<T::Error>>,
    source: SourceNode<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    // TODO: Admit child mapping construction and returned-result custody under the original context.
    operation
        .with_child(
            |source| ModelProjectionError::Domain { source },
            |child| T::with_source(child, source, visitor).map(ControlFlow::Continue),
        )
        .map(|outcome| match outcome {
            ControlFlow::Continue(projected) => projected,
            ControlFlow::Break(()) => Projection::Stopped,
        })
}

pub(super) fn buffered<T: BufferedSourceModel>(
    operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<T::Error>>,
    source: BufferedSource<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    // TODO: Admit child mapping construction and returned-result custody under the original context.
    operation
        .with_child(
            |source| ModelProjectionError::Domain { source },
            |child| T::with_buffered_source(child, source, visitor).map(ControlFlow::Continue),
        )
        .map(|outcome| match outcome {
            ControlFlow::Continue(projected) => projected,
            ControlFlow::Break(()) => Projection::Stopped,
        })
}

/// Caller custody for direct model preparation and its result handoff.
///
/// # Errors
/// Pending projection, unsupported capability or unrepresentable workspace.
pub fn model_source_factory_bytes<T: SourceModel>()
-> Result<ControlFlow<(), u64>, ModelProjectionError<T::Error>> {
    if check_direct_model::<T>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    ModelProjectionBootstrap::<SourceNode<'_>, T::Error, DirectModelSource, T>::factory_bytes()
        .map(ControlFlow::Continue)
        .map_err(ModelProjectionError::from)
}

/// Caller custody for staged model preparation and its result handoff.
///
/// # Errors
/// The required workspace size cannot be represented.
pub fn model_staged_factory_bytes<T: SourceModel>() -> Result<u64, crate::ProjectionError> {
    ModelProjectionBootstrap::<crate::StagedSource<'_>, T::Error, StagedModelSource, T>::factory_bytes()
}

/// Caller custody for acquired model preparation and its result handoff.
///
/// # Errors
/// The required workspace size cannot be represented.
pub fn model_acquired_factory_bytes<T: SourceModel>() -> Result<u64, crate::ProjectionError> {
    ModelProjectionBootstrap::<BufferedSource<'_>, T::Error, AcquiredModelSource, T>::factory_bytes(
    )
}

/// Caller custody for buffered model preparation and its result handoff.
///
/// # Errors
/// The required workspace size cannot be represented.
pub fn buffered_model_factory_bytes<T: BufferedSourceModel>() -> Result<u64, crate::ProjectionError>
{
    ModelProjectionBootstrap::<BufferedSource<'_>, T::Error, BufferedModelSource, T>::factory_bytes(
    )
}

/// A projection prepared on the original account, a stop, or the refusal of its preparation.
type PreparedProjection<'context, 'account, Entrance, T, Error, Strategy> = Result<
    ControlFlow<(), ModelProjectionBootstrap<'context, 'account, Entrance, Error, Strategy, T>>,
    ModelProjectionError<Error>,
>;

/// Prepares the original account for a direct model entrance.
/// A governed caller owns the factory attempt and result handoff.
///
/// # Errors
/// Original account or scoped projection refusal.
pub fn prepare_model_source<'context, 'account, 'source, T: SourceModel>(
    context: &'context SourceContext<'account>,
) -> PreparedProjection<
    'context,
    'account,
    SourceNode<'source>,
    T,
    <T as SourceModel>::Error,
    DirectModelSource,
> {
    if check_direct_model::<T>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    ModelProjectionBootstrap::new(
        context,
        model_protocol_producer::producer::<SourceNode<'source>, T::Error>,
    )
}

/// Checks the direct model capability before its caller reserves factory custody.
///
/// # Errors
/// Original pending projection or unsupported source capability.
pub fn check_direct_model<T: SourceModel>()
-> Result<ControlFlow<()>, ModelProjectionError<T::Error>> {
    if model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if T::SOURCE_CONTRACT == SourceContract::Staged {
        return Err(ModelProjectionError::Staging {
            source: crate::SourceStagingError::UnpreparedNode,
        });
    }
    if T::SOURCE_CONTRACT == SourceContract::Buffered {
        return Err(ModelProjectionError::Acquisition {
            source: BufferedSourceError::Acquisition(
                crate::BufferedAcquisitionError::UnacquiredNode,
            ),
        });
    }
    Ok(ControlFlow::Continue(()))
}

/// Prepares the original account for a staged model entrance.
/// A governed caller owns the factory attempt and result handoff.
///
/// # Errors
/// Original account or scoped projection refusal.
pub fn prepare_staged_model<'context, 'account, 'source, T: SourceModel>(
    context: &'context SourceContext<'account>,
) -> PreparedProjection<
    'context,
    'account,
    crate::StagedSource<'source>,
    T,
    <T as SourceModel>::Error,
    StagedModelSource,
> {
    ModelProjectionBootstrap::new(
        context,
        model_protocol_producer::producer::<crate::StagedSource<'source>, T::Error>,
    )
}

/// Prepares the original account for an acquired model entrance.
/// A governed caller owns the factory attempt and result handoff.
///
/// # Errors
/// Original account or scoped projection refusal.
pub fn prepare_acquired_model<'context, 'account, 'source, T: SourceModel>(
    context: &'context SourceContext<'account>,
) -> PreparedProjection<
    'context,
    'account,
    BufferedSource<'source>,
    T,
    <T as SourceModel>::Error,
    AcquiredModelSource,
> {
    ModelProjectionBootstrap::new(
        context,
        model_protocol_producer::producer::<BufferedSource<'source>, T::Error>,
    )
}

/// Prepares the original account for a buffered model entrance.
/// A governed caller owns the factory attempt and result handoff.
///
/// # Errors
/// Original account or scoped projection refusal.
pub fn prepare_buffered_model<'context, 'account, 'source, T: BufferedSourceModel>(
    context: &'context SourceContext<'account>,
) -> PreparedProjection<
    'context,
    'account,
    BufferedSource<'source>,
    T,
    <T as BufferedSourceModel>::Error,
    BufferedModelSource,
> {
    ModelProjectionBootstrap::new(
        context,
        model_protocol_producer::producer::<BufferedSource<'source>, T::Error>,
    )
}

/// Checks one direct model delivery without inventing acquisition for a raw node.
/// The governed caller owns the preparation attempt and returned result through transfer.
///
/// # Errors
/// Original model refusal, unavailable acquisition or the common protocol failure.
pub fn project_model_source<'source, T: SourceModel>(
    bootstrap: ModelProjectionBootstrap<
        '_,
        '_,
        SourceNode<'source>,
        T::Error,
        DirectModelSource,
        T,
    >,
    source: SourceNode<'source>,
    consumer: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    if model_projection_checkpoint::<T::Error>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    project_prepared_model(bootstrap, source, direct::<T>, consumer)
}

/// Checks one format-prepared operation while retaining its scoped witness.
/// The governed caller owns the preparation attempt and returned result through transfer.
///
/// # Errors
/// Unsupported staged operation, original model refusal or common protocol failure.
pub fn project_model_staged_source<'source, T: SourceModel>(
    bootstrap: ModelProjectionBootstrap<
        '_,
        '_,
        crate::StagedSource<'source>,
        T::Error,
        StagedModelSource,
        T,
    >,
    source: crate::StagedSource<'source>,
    consumer: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    project_prepared_model(bootstrap, source, T::with_staged_source, consumer)
}

/// Checks one explicit acquired operation while retaining the typed witness.
/// The governed caller owns the preparation attempt and returned result through transfer.
///
/// # Errors
/// Unsupported model operation, original model refusal or common protocol failure.
pub fn project_model_acquired_source<'source, T: SourceModel>(
    bootstrap: ModelProjectionBootstrap<
        '_,
        '_,
        BufferedSource<'source>,
        T::Error,
        AcquiredModelSource,
        T,
    >,
    source: BufferedSource<'source>,
    consumer: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    project_prepared_model(bootstrap, source, T::with_acquired_source, consumer)
}

/// Checks one statically supported buffered model conversion.
/// The governed caller owns the preparation attempt and returned result through transfer.
///
/// # Errors
/// Original buffered model refusal or common protocol failure.
pub fn project_buffered_model_source<'source, T: BufferedSourceModel>(
    bootstrap: ModelProjectionBootstrap<
        '_,
        '_,
        BufferedSource<'source>,
        T::Error,
        BufferedModelSource,
        T,
    >,
    source: BufferedSource<'source>,
    consumer: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<T::Error>> {
    project_prepared_model(bootstrap, source, buffered::<T>, consumer)
}

fn project_prepared_model<Source, Domain: Error + 'static, Mode, Model>(
    bootstrap: ModelProjectionBootstrap<'_, '_, Source, Domain, Mode, Model>,
    source: Source,
    action: ModelAction<Source, Domain>,
    consumer: &mut ModelVisitor<'_>,
) -> Result<Projection, ModelProjectionError<Domain>> {
    let context = bootstrap.context();
    if bootstrap.uses_local_scope() {
        if context
            .require_local_source_checkpoint()
            .map_err(crate::traversal::root_scope::record_located)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        return super::model_visit::project_local_model_with_setup(
            context, source, action, consumer, bootstrap,
        );
    }
    let ControlFlow::Continue(preparation) = ModelOperationPreparation::new(
        context,
        model_protocol_producer::producer::<Source, Domain>,
    )?
    else {
        return Ok(Projection::Stopped);
    };
    if bootstrap.finish()?.is_break() {
        return Ok(Projection::Stopped);
    }
    checked_model_operation(context, preparation, source, action, consumer)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ops::ControlFlow;

    use super::*;
    use crate::source::test_support::{DropAction, LimitedScratchAccount};

    thread_local! {
        static MODEL_FAILED: Cell<bool> = const { Cell::new(false) };
        static MAPPER_RETIRED: Cell<bool> = const { Cell::new(false) };
        static OUTPUT_RETIRED: Cell<bool> = const { Cell::new(false) };
    }

    struct MapperRetirementModel;

    impl SourceModel for MapperRetirementModel {
        type Error = std::io::Error;

        fn visit_source_failure_diagnostics(
            _: &mut Self::Error,
            _: &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
            Ok(ControlFlow::Continue(()))
        }

        fn with_source(
            operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
            _: SourceNode<'_>,
            _: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            struct Output;
            impl Drop for Output {
                fn drop(&mut self) {
                    OUTPUT_RETIRED.with(|retired| retired.set(true));
                }
            }
            let guard = DropAction(Some(|| {
                MAPPER_RETIRED.with(|retired| retired.set(true));
                assert!(matches!(
                    operation.fail(std::io::Error::from(std::io::ErrorKind::InvalidData)),
                    Ok(ControlFlow::Break(()))
                ));
            }));
            let outcome = operation.with_child(
                move |source: std::io::Error| {
                    let _ = &guard;
                    source
                },
                |_| Ok(ControlFlow::Continue(Output)),
            )?;
            match outcome {
                ControlFlow::Break(()) => Ok(Projection::Stopped),
                ControlFlow::Continue(_) => panic!("mapper stop exposed the child output"),
            }
        }
    }

    #[test]
    fn mapper_retirement_stop_is_selected_by_the_actual_model_producer() {
        MAPPER_RETIRED.with(|retired| retired.set(false));
        OUTPUT_RETIRED.with(|retired| retired.set(false));
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let ControlFlow::Continue(bytes) =
            model_source_factory_bytes::<MapperRetirementModel>().unwrap()
        else {
            panic!("factory stopped")
        };
        let factory = context.reserve(1, bytes).unwrap();
        let ControlFlow::Continue(bootstrap) =
            prepare_model_source::<MapperRetirementModel>(&context).unwrap()
        else {
            panic!("bootstrap stopped")
        };
        drop(factory);
        let outcome =
            project_model_source::<MapperRetirementModel>(bootstrap, SourceNode::Null, &mut |_| {
                panic!("consumer after mapper stop")
            });
        assert!(
            matches!(outcome, Err(ModelProjectionError::Domain { source }) if source.kind() == std::io::ErrorKind::InvalidData)
        );
        assert!(MAPPER_RETIRED.with(Cell::get));
        assert!(OUTPUT_RETIRED.with(Cell::get));
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    struct FailingModel;

    impl SourceModel for FailingModel {
        type Error = std::io::Error;

        fn visit_source_failure_diagnostics(
            _: &mut Self::Error,
            _: &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
            Ok(ControlFlow::Continue(()))
        }

        fn with_source(
            _: &crate::ModelOperation<'_, '_, '_, Self::Error>,
            _: SourceNode<'_>,
            _: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            MODEL_FAILED.with(|failed| failed.set(true));
            Err(std::io::Error::from(std::io::ErrorKind::InvalidData))
        }
    }

    struct EarlyFailingModel;

    impl SourceModel for EarlyFailingModel {
        type Error = std::io::Error;

        fn visit_source_failure_diagnostics(
            _: &mut Self::Error,
            _: &mut crate::SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, crate::SourceDiagnosticFinalizationError> {
            Ok(ControlFlow::Continue(()))
        }

        fn with_source(
            operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
            _: SourceNode<'_>,
            _: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            let grant = operation
                .context()
                .reserve(1, 1)
                .map_err(|_| std::io::Error::other("test model admission refused"))?;
            let outcome = operation.fail(std::io::Error::from(std::io::ErrorKind::InvalidData));
            MODEL_FAILED.with(|failed| failed.set(true));
            drop(grant);
            outcome.map(|_| Projection::Stopped)
        }
    }

    #[test]
    fn early_model_failure_precedes_its_actual_raw_grant_release() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

        #[derive(Debug)]
        struct Account<'a> {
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
                if MODEL_FAILED.with(|failed| failed.replace(false)) {
                    self.attempted.set(true);
                    crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        MODEL_FAILED.with(|failed| failed.set(false));
        let attempted = Cell::new(false);
        let account = Account {
            attempted: &attempted,
            retained: Cell::new(0),
        };
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let ControlFlow::Continue(bytes) =
            model_source_factory_bytes::<EarlyFailingModel>().unwrap()
        else {
            panic!("model factory stopped");
        };
        let factory = context.reserve(1, bytes).unwrap();
        let ControlFlow::Continue(bootstrap) =
            prepare_model_source::<EarlyFailingModel>(&context).unwrap()
        else {
            panic!("model bootstrap stopped");
        };
        drop(factory);
        let outcome =
            project_model_source::<EarlyFailingModel>(bootstrap, SourceNode::Null, &mut |_| {
                panic!("unexpected delivery")
            });
        assert!(
            matches!(outcome, Err(ModelProjectionError::Domain { source }) if source.kind() == std::io::ErrorKind::InvalidData)
        );
        assert!(attempted.get());
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }

    #[test]
    fn selected_model_error_precedes_a_later_release_fault() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

        #[derive(Debug)]
        struct Account<'a> {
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
                let bytes = count.checked_mul(size).unwrap();
                self.retained
                    .set(self.retained.get().checked_sub(bytes).unwrap());
                if MODEL_FAILED.with(Cell::get) {
                    self.attempted.set(true);
                    crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        MODEL_FAILED.with(|failed| failed.set(false));
        let attempted = Cell::new(false);
        let account = Account {
            attempted: &attempted,
            retained: Cell::new(0),
        };
        let context = SourceContext::charged(&account);
        let ControlFlow::Continue(factory_bytes) =
            model_source_factory_bytes::<FailingModel>().unwrap()
        else {
            panic!("model factory stopped");
        };
        let factory = context.reserve(1, factory_bytes).unwrap();
        let ControlFlow::Continue(bootstrap) =
            prepare_model_source::<FailingModel>(&context).unwrap()
        else {
            panic!("model bootstrap stopped");
        };
        drop(factory);
        let outcome =
            project_model_source::<FailingModel>(bootstrap, SourceNode::Null, &mut |_| {
                panic!("unexpected delivery")
            });
        assert!(
            matches!(outcome, Err(ModelProjectionError::Domain { source }) if source.kind() == std::io::ErrorKind::InvalidData)
        );
        assert!(attempted.get(), "the later release fault must be attempted");
        assert_eq!(account.retained.get(), 0);
        MODEL_FAILED.with(|failed| failed.set(false));
    }

    #[test]
    fn prior_protocol_fault_precedes_model_and_admission() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

        #[derive(Debug)]
        struct Account(Cell<usize>);
        impl ScratchAccount for Account {
            fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
                self.0.set(self.0.get() + 1);
                Err(ScratchRefusal)
            }
            fn release(&self, _: ReleaseToken, _: u64, _: u64) {
                panic!("an unadmitted grant cannot be released");
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        MODEL_FAILED.with(|failed| failed.set(false));
        let account = Account(Cell::new(0));
        let context = SourceContext::charged(&account);
        let _scope = crate::traversal::root_scope::RootScope::enter();
        crate::traversal::root_scope::record_fault(crate::ProjectionError::ZeroRoot);
        let outcome = prepare_model_source::<FailingModel>(&context);
        assert!(matches!(
            outcome,
            Err(ModelProjectionError::Protocol {
                source: crate::ProjectionError::ZeroRoot
            })
        ));
        assert!(!MODEL_FAILED.with(Cell::get));
        assert_eq!(
            account.0.get(),
            0,
            "a prior protocol fault prevents admission"
        );
    }

    #[test]
    fn exhausted_bootstrap_precedes_model_delivery_and_preserves_sibling() {
        let account = LimitedScratchAccount::new(1);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let operations = Cell::new(0);
        let outcome = match prepare_model_source::<u8>(&context) {
            Ok(ControlFlow::Continue(bootstrap)) => {
                project_model_source::<u8>(bootstrap, SourceNode::Number("7"), &mut |_| {
                    operations.set(operations.get() + 1);
                    ControlFlow::Continue(())
                })
            }
            Ok(ControlFlow::Break(())) => Ok(Projection::Stopped),
            Err(source) => Err(source),
        };
        assert!(matches!(outcome, Err(ModelProjectionError::Scratch(_))));
        assert_eq!(operations.get(), 0);
        assert_eq!(account.retained(), 1);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn receiving_frame_refusal_precedes_model_delivery_and_preserves_sibling() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

        #[derive(Debug, bon::Builder)]
        struct Account {
            #[builder(default)]
            refuse_next: Cell<bool>,
            #[builder(default)]
            refused: Cell<bool>,
            #[builder(default)]
            retained: Cell<u64>,
        }
        impl ScratchAccount for Account {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                if self.refuse_next.replace(false) {
                    self.refused.set(true);
                    return Err(ScratchRefusal);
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
        let ControlFlow::Continue(bytes) = model_source_factory_bytes::<u8>().unwrap() else {
            panic!("model factory stopped");
        };
        let factory = context.reserve(1, bytes).unwrap();
        let ControlFlow::Continue(bootstrap) = prepare_model_source::<u8>(&context).unwrap() else {
            panic!("model bootstrap stopped");
        };
        drop(factory);
        account.refuse_next.set(true);
        let outcome = project_model_source::<u8>(bootstrap, SourceNode::Number("7"), &mut |_| {
            panic!("delivery after receiving frame refusal")
        });
        assert!(matches!(outcome, Err(ModelProjectionError::Scratch(_))));
        assert!(
            account.refused.get(),
            "the receiving frame reservation must be attempted"
        );
        assert_eq!(account.retained.get(), 1);

        let factory = context.reserve(1, bytes).unwrap();
        let ControlFlow::Continue(bootstrap) = prepare_model_source::<u8>(&context).unwrap() else {
            panic!("model bootstrap did not recover");
        };
        drop(factory);
        let mut delivered = false;
        let outcome = project_model_source::<u8>(bootstrap, SourceNode::Number("7"), &mut |_| {
            delivered = true;
            ControlFlow::Continue(())
        });
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert!(delivered);
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }

    #[test]
    fn builder_construction_refusal_precedes_model_and_allows_reuse() {
        use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt};

        #[derive(Debug, bon::Builder)]
        struct Account {
            #[builder(default)]
            remaining: Cell<Option<usize>>,
            #[builder(default)]
            refused: Cell<bool>,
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
                        self.refused.set(true);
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

        MODEL_FAILED.with(|failed| failed.set(false));
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let ControlFlow::Continue(bytes) = model_source_factory_bytes::<FailingModel>().unwrap()
        else {
            panic!("model factory stopped");
        };
        let factory = context.reserve(1, bytes).unwrap();
        let ControlFlow::Continue(bootstrap) =
            prepare_model_source::<FailingModel>(&context).unwrap()
        else {
            panic!("model bootstrap stopped");
        };
        drop(factory);
        account.remaining.set(Some(2));
        let outcome =
            project_model_source::<FailingModel>(bootstrap, SourceNode::Null, &mut |_| {
                panic!("delivery after builder refusal")
            });
        assert!(matches!(outcome, Err(ModelProjectionError::Scratch(_))));
        assert!(
            account.refused.get(),
            "the construction admission must be attempted"
        );
        assert!(!MODEL_FAILED.with(Cell::get));
        assert_eq!(account.retained.get(), 1);

        let factory = context.reserve(1, bytes).unwrap();
        let ControlFlow::Continue(bootstrap) =
            prepare_model_source::<FailingModel>(&context).unwrap()
        else {
            panic!("model bootstrap did not recover");
        };
        drop(factory);
        let outcome =
            project_model_source::<FailingModel>(bootstrap, SourceNode::Null, &mut |_| {
                panic!("unexpected model delivery")
            });
        assert!(
            matches!(outcome, Err(ModelProjectionError::Domain { source }) if source.kind() == std::io::ErrorKind::InvalidData)
        );
        assert!(MODEL_FAILED.with(Cell::get));
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
        MODEL_FAILED.with(|failed| failed.set(false));
    }
}
