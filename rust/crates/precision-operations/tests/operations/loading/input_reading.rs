use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use precision_binary_model::InputIdentity;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_loader::{LoadError, LoadedImage, Loader};
use precision_loader_object::ObjectLoader;
use precision_operations::{AnalysisParts, OperationError, OperationsConfig};
use precision_pass_host::{PassBudget, PassContext, PassFailureKind, PassStop};
use precision_resource_bounds::{
    BoundDeclarations, ResourceBound, ResourceBoundError, ResourceBounds,
};

use crate::support::{Workspace, human};

#[derive(Debug, bon::Builder)]
struct ObservingLoader {
    calls: Arc<AtomicUsize>,
    payload_bytes: usize,
}

impl Loader for ObservingLoader {
    fn resource_declarations(&self) -> BoundDeclarations {
        ObjectLoader.resource_declarations()
    }

    fn load_in_context(
        &self,
        input: &[u8],
        context: &PassContext,
    ) -> Result<LoadedImage, LoadError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        PassBudget::new(context).charge_payload(self.payload_bytes)?;
        ObjectLoader.load_in_context(input, context)
    }
}

fn observing_parts(calls: &Arc<AtomicUsize>, payload_bytes: usize) -> AnalysisParts {
    AnalysisParts::builder()
        .loader(Arc::new(
            ObservingLoader::builder()
                .calls(Arc::clone(calls))
                .payload_bytes(payload_bytes)
                .build(),
        ))
        .primary_decoder(Arc::new(IcedDecoder))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .build()
}

fn input_with_padding(workspace: &Workspace) -> std::path::PathBuf {
    let (path, _) = workspace.write_image("read-budget.exe");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.resize(4096, 0);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn input_memory_is_admitted_before_the_loader_runs() {
    let workspace = Workspace::new();
    let path = input_with_padding(&workspace);
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = workspace.operations_with_parts(
        OperationsConfig::builder()
            .bounds(ResourceBounds::builder().pass_memory_bytes(4095).build())
            .build(),
        observing_parts(&calls, 0),
    );
    let error = operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap_err();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let OperationError::Pass(failure) = error else {
        panic!("expected hosted read refusal, got {error:?}");
    };
    assert!(matches!(
        failure.kind(),
        PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 4095,
            attempted: 4096,
        }))
    ));
    let status = operations.status().unwrap();
    assert_eq!(status.inputs(), [] as [InputIdentity; 0]);
    assert!(status.journal_sequence().is_none());
    let (healthy, identity) = workspace.write_image("healthy-after-read-refusal.exe");
    assert_eq!(
        operations
            .load_input(&healthy, &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading completed")
            .image()
            .identity(),
        identity,
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn input_bytes_and_loader_allocations_share_one_memory_budget() {
    let workspace = Workspace::new();
    let path = input_with_padding(&workspace);
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = workspace.operations_with_parts(
        OperationsConfig::builder()
            .bounds(ResourceBounds::builder().pass_memory_bytes(4096).build())
            .build(),
        observing_parts(&calls, 1),
    );
    let error = operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap_err();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let OperationError::Pass(failure) = error else {
        panic!("expected shared loading refusal, got {error:?}");
    };
    assert!(matches!(
        failure.kind(),
        PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 4096,
            attempted: 4097,
        }))
    ));
    let status = operations.status().unwrap();
    assert_eq!(status.inputs(), [] as [InputIdentity; 0]);
    assert!(status.journal_sequence().is_none());
}

#[test]
fn a_loader_declaration_panic_is_contained_before_input_registration() {
    #[derive(Debug)]
    struct PanickingDeclarations;
    impl Loader for PanickingDeclarations {
        fn resource_declarations(&self) -> BoundDeclarations {
            panic!("the loader declaration panics on purpose");
        }

        fn load_in_context(&self, _: &[u8], _: &PassContext) -> Result<LoadedImage, LoadError> {
            panic!("a refused declaration must prevent loading");
        }
    }
    let workspace = Workspace::new();
    let (path, identity) = workspace.write_image("declaration-panic.exe");
    let operations = workspace.operations_with_parts(
        OperationsConfig::builder().build(),
        AnalysisParts::builder()
            .loader(Arc::new(PanickingDeclarations))
            .primary_decoder(Arc::new(IcedDecoder))
            .secondary_decoder(Arc::new(YaxpeaxDecoder))
            .build(),
    );
    let error = operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap_err();
    let OperationError::Pass(failure) = error else {
        panic!("expected contained declaration panic");
    };
    assert!(matches!(failure.kind(), PassFailureKind::Panicked { .. }));
    let status = operations.status().unwrap();
    assert_eq!(status.inputs(), [] as [InputIdentity; 0]);
    assert!(status.journal_sequence().is_none());
    assert!(!workspace.root().join(".precision/in-flight.json").exists());
    drop(operations);
    assert_eq!(
        workspace
            .operations()
            .load_input(&path, &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading completed")
            .image()
            .identity(),
        identity
    );
}

#[test]
fn declaration_reading_and_loading_keep_the_original_project_clock_deadline() {
    use precision_clock::ManualClock;
    use std::time::Duration;

    #[derive(Debug, bon::Builder)]
    struct AdvancingDeclarations {
        clock: Arc<ManualClock>,
        load_calls: Arc<AtomicUsize>,
    }
    impl Loader for AdvancingDeclarations {
        fn resource_declarations(&self) -> BoundDeclarations {
            self.clock.advance(Duration::from_millis(2));
            ObjectLoader.resource_declarations()
        }

        fn load_in_context(
            &self,
            input: &[u8],
            context: &PassContext,
        ) -> Result<LoadedImage, LoadError> {
            self.load_calls.fetch_add(1, Ordering::SeqCst);
            ObjectLoader.load_in_context(input, context)
        }
    }
    let workspace = Workspace::new();
    let (path, _) = workspace.write_image("shared-deadline.exe");
    let clock = Arc::new(ManualClock::new());
    let load_calls = Arc::new(AtomicUsize::new(0));
    let operations = workspace.operations_with_clock(
        OperationsConfig::builder()
            .bounds(ResourceBounds::builder().pass_time_budget_ms(3).build())
            .build(),
        AnalysisParts::builder()
            .loader(Arc::new(
                AdvancingDeclarations::builder()
                    .clock(Arc::clone(&clock))
                    .load_calls(Arc::clone(&load_calls))
                    .build(),
            ))
            .primary_decoder(Arc::new(IcedDecoder))
            .secondary_decoder(Arc::new(YaxpeaxDecoder))
            .build(),
        clock,
    );
    let error = operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap_err();
    let OperationError::Pass(failure) = error else {
        panic!("expected original deadline refusal");
    };
    assert!(
        matches!(failure.kind(), PassFailureKind::BudgetExceeded { budget, elapsed }
        if *budget == Duration::from_millis(3) && *elapsed >= Duration::from_millis(4))
    );
    assert_eq!(load_calls.load(Ordering::SeqCst), 0);
    let status = operations.status().unwrap();
    assert_eq!(status.inputs(), [] as [InputIdentity; 0]);
    assert!(status.journal_sequence().is_none());
}
