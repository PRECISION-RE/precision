//! A pass that fails fails alone; a pass left running by a dead process is disabled at the next start; safe mode
//! admits built-in passes that are asked for and nothing else.

use std::{sync::Arc, time::Duration};

use precision_clock::ManualClock;
use precision_operations::{FileInFlightRecord, OperationError, OperationsConfig};
use precision_pass_host::{
    InFlightRecord, Pass, PassContext, PassFailureKind, PassIdentity, PassRefusal, PassStop,
    PassTrigger,
};
use precision_resource_bounds::ResourceBounds;

use crate::support::{PAGE_LINES, Workspace, human, parts};

/// A pass that panics.
struct Panicking(PassIdentity);

impl Pass for Panicking {
    type Output = ();

    fn identity(&self) -> &PassIdentity {
        &self.0
    }

    fn run(&self, _context: &PassContext) -> Result<std::ops::ControlFlow<()>, PassStop> {
        panic!("the extension pass panics on purpose");
    }
}

/// A pass that spends its budget after it enters the host.
struct BudgetOverrun {
    identity: PassIdentity,
    clock: Arc<ManualClock>,
    spent: Duration,
}

impl Pass for BudgetOverrun {
    type Output = ();

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn run(&self, context: &PassContext) -> Result<std::ops::ControlFlow<()>, PassStop> {
        context.checkpoint()?;
        self.clock.advance(self.spent);
        context.checkpoint()?;
        Ok(std::ops::ControlFlow::Continue(()))
    }
}

fn in_flight_file(workspace: &Workspace) -> std::path::PathBuf {
    workspace.root().join(".precision").join("in-flight.json")
}

#[test]
fn a_pass_that_panics_fails_alone_with_its_identity_and_the_operations_keep_working() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let identity = PassIdentity::extension("faulty").unwrap();

    let failure = operations
        .host()
        .run(&Panicking(identity.clone()), PassTrigger::Requested)
        .unwrap_err();

    assert_eq!(failure.identity(), &identity);
    assert!(
        matches!(failure.kind(), PassFailureKind::Panicked { .. }),
        "{failure:?}"
    );
    let (path, _) = workspace.write_image("small.exe");
    assert!(
        operations
            .load_input(&path, &human("cli", "alice"))
            .unwrap()
            .is_continue()
    );
    assert!(
        !in_flight_file(&workspace).exists(),
        "a pass that ended leaves no record"
    );
}

#[test]
fn a_pass_that_overruns_its_time_budget_fails_alone_with_a_typed_error() {
    let workspace = Workspace::new();
    let clock = Arc::new(ManualClock::new());
    let operations = workspace.operations_with_clock(
        OperationsConfig::builder()
            .bounds(ResourceBounds::builder().pass_time_budget_ms(20).build())
            .build(),
        parts(),
        clock.clone(),
    );
    let identity = PassIdentity::extension("slow").unwrap();
    let spent = Duration::from_millis(21);
    let pass = BudgetOverrun {
        identity: identity.clone(),
        clock,
        spent,
    };

    let failure = operations
        .host()
        .run(&pass, PassTrigger::Requested)
        .unwrap_err();

    assert_eq!(failure.identity(), &identity);
    assert!(
        matches!(failure.kind(), PassFailureKind::BudgetExceeded { budget, elapsed }
            if *budget == Duration::from_millis(20) && *elapsed == spent),
        "{failure:?}"
    );
}

#[test]
fn a_pass_left_running_by_a_dead_process_is_disabled_at_the_next_start() {
    let workspace = Workspace::new();
    let (path, identity) = workspace.write_image("small.exe");
    {
        let operations = workspace.operations();
        operations
            .load_input(&path, &human("cli", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading completed");
    }
    // The process died inside the sweep: the record keeps the pass.
    let record = FileInFlightRecord::new(in_flight_file(&workspace));
    record
        .begin(&PassIdentity::built_in("linear-disassembly").unwrap())
        .unwrap();
    drop(record);

    let operations = workspace.operations();
    let error = operations
        .disassemble_linear(identity, ".text", None, PAGE_LINES)
        .unwrap_err();

    assert_eq!(operations.disabled_at_start().len(), 1);
    let OperationError::Pass(failure) = error else {
        panic!("expected a pass failure, got {error:?}");
    };
    assert!(
        matches!(
            failure.kind(),
            PassFailureKind::NotAdmitted(PassRefusal::Disabled)
        ),
        "{failure:?}"
    );
    // Another pass still runs, and the next start forgets the death.
    assert!(
        operations
            .compare_decoders(identity, ".text")
            .unwrap()
            .is_continue()
    );
    drop(operations);
    let again = workspace.operations();
    assert_eq!(again.disabled_at_start().len(), 0);
    assert!(
        again
            .disassemble_linear(identity, ".text", None, PAGE_LINES)
            .unwrap()
            .is_continue()
    );
}

#[test]
fn safe_mode_runs_the_built_in_passes_that_are_asked_for() {
    let workspace = Workspace::new();
    let (path, identity) = workspace.write_image("small.exe");
    let operations = workspace.operations_with(OperationsConfig::builder().safe_mode(true).build());
    operations
        .load_input(&path, &human("cli", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading completed");

    assert!(operations.is_safe_mode());
    assert!(
        operations
            .disassemble_linear(identity, ".text", None, PAGE_LINES)
            .unwrap()
            .is_continue()
    );
}

#[test]
fn safe_mode_refuses_extensions_and_the_passes_nobody_asked_for() {
    let workspace = Workspace::new();
    let operations = workspace.operations_with(OperationsConfig::builder().safe_mode(true).build());
    let selection = operations.host().selection();

    let extension = selection.admit(
        &PassIdentity::extension("any").unwrap(),
        PassTrigger::Requested,
    );
    let automatic = selection.admit(
        &PassIdentity::built_in("any").unwrap(),
        PassTrigger::Automatic,
    );

    assert_eq!(extension, Err(PassRefusal::ExtensionInSafeMode));
    assert_eq!(automatic, Err(PassRefusal::AutomaticInSafeMode));
}

#[test]
fn the_in_flight_file_names_the_pass_while_it_runs_and_not_after() {
    let workspace = Workspace::new();
    let operations = workspace.operations();
    let probe = Observing {
        identity: PassIdentity::extension("observed").unwrap(),
        path: in_flight_file(&workspace),
    };

    operations
        .host()
        .run(&probe, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    assert!(!in_flight_file(&workspace).exists());
}

#[test]
fn a_prior_typed_stop_precedes_cached_input_access() {
    let workspace = Workspace::new();
    let (path, identity) = workspace.write_image("small.exe");
    let operations = workspace.operations();
    assert!(
        operations
            .load_input(&path, &human("cli", "alice"))
            .unwrap()
            .is_continue()
    );

    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(operations.image(identity).unwrap().is_break());
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(operations.image(identity).unwrap().is_continue());
}

#[test]
fn a_prior_protocol_fault_precedes_cached_input_access() {
    use precision_wire_model::{NodeVisitor, ProjectionError, WireValue};
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct Missing;
    impl WireValue for Missing {
        fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }
    struct Probe<'a>(&'a dyn Fn());
    impl std::fmt::Debug for Probe<'_> {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.debug_struct("Probe").finish_non_exhaustive()
        }
    }
    impl WireValue for Probe<'_> {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            let _ = precision_wire_model::visit_child(&Missing, visitor);
            (self.0)();
            ControlFlow::Break(())
        }
    }

    let workspace = Workspace::new();
    let (path, identity) = workspace.write_image("small.exe");
    let operations = workspace.operations();
    assert!(
        operations
            .load_input(&path, &human("cli", "alice"))
            .unwrap()
            .is_continue()
    );
    let check = || {
        let failure = operations.image(identity).unwrap_err();
        let mut cause: Option<&dyn std::error::Error> = Some(&failure);
        assert!(
            std::iter::from_fn(|| {
                let current = cause?;
                cause = current.source();
                Some(current)
            })
            .any(|cause| matches!(
                cause.downcast_ref::<ProjectionError>(),
                Some(ProjectionError::ZeroRoot)
            ))
        );
    };
    let result = precision_wire_model::project(&Probe(&check), &mut |_| ControlFlow::Continue(()));
    assert_eq!(result, Err(ProjectionError::ZeroRoot));
    assert!(operations.image(identity).unwrap().is_continue());
}

/// A pass that checks, while it runs, that the in-flight file names it.
struct Observing {
    identity: PassIdentity,
    path: std::path::PathBuf,
}

impl Pass for Observing {
    type Output = ();

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn run(&self, _context: &PassContext) -> Result<std::ops::ControlFlow<()>, PassStop> {
        let text = std::fs::read_to_string(&self.path).map_err(PassStop::failed)?;
        assert!(text.contains("observed"), "{text}");
        Ok(std::ops::ControlFlow::Continue(()))
    }
}
