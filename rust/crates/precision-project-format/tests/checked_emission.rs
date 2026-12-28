//! Original checkpoint and workspace ownership during canonical emission.

#![cfg(test)]
#![forbid(unsafe_code)]

use std::ops::ControlFlow;

use precision_project_format::{
    ByteSink, CheckedEmissionError, EmissionMode, SourceError, StoredRootError,
    emit_scoped_checked, validate_stored_root_checked,
};
use precision_resource_bounds::{ResourceBounds, ScopedMemory};

#[test]
fn original_checkpoint_failure_stops_inside_text_and_releases_only_its_frame() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut sink = ByteSink::default();
    let mut checkpoints = 0;
    let error = emit_scoped_checked(
        &"abcd",
        EmissionMode::Record,
        &mut sink,
        &memory,
        &mut || {
            checkpoints += 1;
            if checkpoints == 4 {
                Err(std::io::Error::other("original checkpoint"))
            } else {
                Ok(())
            }
        },
    )
    .unwrap_err();
    assert!(
        matches!(error, CheckedEmissionError::Checkpoint(source) if source.to_string() == "original checkpoint")
    );
    assert_eq!(sink.into_bytes(), b"\"a");
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn completion_checkpoint_refuses_after_the_last_emitted_byte() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let mut sink = ByteSink::default();
    let mut checkpoints = 0;
    let error = emit_scoped_checked(&"a", EmissionMode::Record, &mut sink, &memory, &mut || {
        checkpoints += 1;
        if checkpoints == 4 {
            Err(std::io::Error::other("completion stop"))
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert!(
        matches!(error, CheckedEmissionError::Checkpoint(source) if source.to_string() == "completion stop")
    );
    assert_eq!(sink.into_bytes(), b"\"a\"");
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn checked_emission_unwind_releases_its_workspace_without_releasing_siblings() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let mut sink = ByteSink::default();
    let mut checkpoints = 0;
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = emit_scoped_checked(
            &"text",
            EmissionMode::Identity,
            &mut sink,
            &memory,
            &mut || {
                checkpoints += 1;
                assert!(checkpoints != 3, "checkpoint unwind");
                Ok::<_, std::io::Error>(())
            },
        );
    }));
    assert!(unwind.is_err());
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn checked_stored_root_keeps_the_original_stop_inside_a_valid_large_source() {
    let value = vec![true; 1024];
    let bytes = precision_project_format::encode_record(&value).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let checkpoints = std::cell::Cell::new(0);
    let error = validate_stored_root_checked::<Vec<bool>, _, _>(
        &bytes,
        EmissionMode::Record,
        &memory,
        &|| {
            checkpoints.set(checkpoints.get() + 1);
            if checkpoints.get() == 64 {
                Err(std::io::Error::other("original stored source checkpoint"))
            } else {
                Ok(())
            }
        },
    )
    .unwrap_err();
    assert!(
        matches!(error, StoredRootError::Source { source: SourceError::Checkpoint { source, .. } } if source.to_string() == "original stored source checkpoint")
    );
    assert_eq!(memory.retained_bytes(), 32);
    assert!(matches!(
        validate_stored_root_checked::<Vec<bool>, _, _>(
            &bytes,
            EmissionMode::Record,
            &memory,
            &|| Ok::<_, std::io::Error>(()),
        ),
        Ok(ControlFlow::Continue(()))
    ));
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn earlier_typed_stop_precedes_workspace_admission_and_sink_effects() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let memory = ScopedMemory::new(&bounds);
    let mut sink = ByteSink::default();
    let mut checkpoints = 0;
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        assert!(matches!(
            emit_scoped_checked(
                &"source",
                EmissionMode::Identity,
                &mut sink,
                &memory,
                &mut || {
                    checkpoints += 1;
                    Ok::<_, std::io::Error>(())
                },
            ),
            Ok(ControlFlow::Break(()))
        ));
        Err::<(), _>(std::io::Error::other("original typed failure"))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.to_string() == "original typed failure")
    );
    assert_eq!(checkpoints, 0);
    assert_eq!(sink.into_bytes(), [] as [u8; 0]);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn earlier_protocol_fault_precedes_checked_emission_and_sink_effects() {
    use precision_wire_model::{NodeVisitor, ProjectionError, WireValue};
    use std::cell::{Cell, RefCell};

    #[derive(Debug)]
    struct ZeroRoot;
    impl WireValue for ZeroRoot {
        fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }
    #[derive(Debug)]
    struct Probe<'a> {
        memory: &'a ScopedMemory<'a, ResourceBounds>,
        sink: &'a RefCell<ByteSink>,
        checkpoints: &'a Cell<usize>,
        fault: &'a Cell<bool>,
    }
    impl WireValue for Probe<'_> {
        fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            let _ = precision_wire_model::project(&ZeroRoot, &mut |_| ControlFlow::Continue(()));
            let outcome = emit_scoped_checked(
                &"source",
                EmissionMode::Record,
                &mut *self.sink.borrow_mut(),
                self.memory,
                &mut || {
                    self.checkpoints.set(self.checkpoints.get() + 1);
                    Ok::<_, std::io::Error>(())
                },
            );
            self.fault.set(matches!(
                outcome,
                Err(CheckedEmissionError::Projection(ProjectionError::ZeroRoot))
            ));
            ControlFlow::Break(())
        }
    }
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let memory = ScopedMemory::new(&bounds);
    let sink = RefCell::new(ByteSink::default());
    let checkpoints = Cell::new(0);
    let fault = Cell::new(false);
    let _ = precision_wire_model::project(
        &Probe {
            memory: &memory,
            sink: &sink,
            checkpoints: &checkpoints,
            fault: &fault,
        },
        &mut |_| ControlFlow::Continue(()),
    );
    assert!(fault.get());
    assert_eq!(checkpoints.get(), 0);
    assert_eq!(sink.into_inner().into_bytes(), [] as [u8; 0]);
    assert_eq!(memory.retained_bytes(), 0);
}
