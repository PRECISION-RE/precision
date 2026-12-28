//! Outstanding invocations protect crash records through completion and cleanup refusal.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use precision_pass_host::{
    InFlightRecord, MemoryInFlightRecord, PassFailureKind, PassHost, PassIdentity, PassSelection,
    PassStop, PassTrigger, RecordError,
};
use precision_resource_bounds::ResourceBounds;

use crate::common::{ScriptedPass, built_in, plain_host};

/// A record that refuses the calls it was told to refuse.
#[derive(Debug)]
struct FailingRecord {
    refuse_begin: bool,
    refuse_end: bool,
}

impl InFlightRecord for FailingRecord {
    fn begin(&self, _: &PassIdentity) -> Result<(), RecordError> {
        if self.refuse_begin {
            return Err(RecordError::write_failed(io::Error::other(
                "the disk is full",
            )));
        }
        Ok(())
    }

    fn end(&self, _: &PassIdentity) -> Result<(), RecordError> {
        if self.refuse_end {
            return Err(RecordError::clear_failed(io::Error::other(
                "the disk is gone",
            )));
        }
        Ok(())
    }
}

fn host_over(record: impl InFlightRecord + 'static) -> PassHost {
    PassHost::builder()
        .bounds(ResourceBounds::default())
        .selection(PassSelection::normal())
        .record(Arc::new(record))
        .build()
}

#[test]
fn the_record_holds_the_pass_while_it_runs() {
    let (host, record) = plain_host();
    let seen = Arc::clone(&record);
    let pass = ScriptedPass::new(built_in("watched"), move |_: &_| Ok(seen.running()));

    let report = host
        .run(&pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    assert_eq!(report.into_output(), vec![built_in("watched")]);
}

#[test]
fn a_concurrent_completion_keeps_the_same_identity_until_the_final_run_ends() {
    for failed in [false, true] {
        let (host, record) = plain_host();
        let (ready_send, ready_receive) = std::sync::mpsc::channel();
        let (resume_send, resume_receive) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let host = &host;
            let first = scope.spawn(move || {
                let pass = ScriptedPass::new(built_in("concurrent"), |_: &_| {
                    ready_send.send(()).unwrap();
                    resume_receive.recv().unwrap();
                    Ok(())
                });
                host.run(&pass, PassTrigger::Requested)
            });
            ready_receive
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            let second = ScriptedPass::new(built_in("concurrent"), |_: &_| {
                if failed {
                    Err(PassStop::DeadlineReached)
                } else {
                    Ok(())
                }
            });
            let second_outcome = host.run(&second, PassTrigger::Requested);
            if failed {
                assert!(second_outcome.is_err());
            } else {
                assert!(second_outcome.unwrap().is_continue());
            }
            assert_eq!(record.running(), [built_in("concurrent")]);
            resume_send.send(()).unwrap();
            assert!(first.join().unwrap().unwrap().is_continue());
        });
        assert_eq!(record.running(), [] as [PassIdentity; 0]);
    }
}

#[test]
fn the_record_is_clear_after_a_pass_returned() {
    let (host, record) = plain_host();
    let pass = ScriptedPass::new(built_in("fine"), |_: &_| Ok(()));

    assert!(
        host.run(&pass, PassTrigger::Requested)
            .unwrap()
            .is_continue()
    );

    assert_eq!(record.running(), vec![]);
}

#[test]
fn a_neutral_stop_clears_the_record_without_accepting_a_report() {
    use crate::common::host_with_clock;
    use precision_clock::ManualClock;
    use std::ops::ControlFlow;
    use std::time::Duration;

    let clock = Arc::new(ManualClock::new());
    let (host, record) = host_with_clock(
        ResourceBounds::builder().pass_time_budget_ms(1).build(),
        PassSelection::normal(),
        clock.clone(),
    );
    let pass = ScriptedPass::new(built_in("neutral"), |_: &_| Ok(()));
    let outcome = host
        .run_with(&pass, PassTrigger::Requested, |_| {
            clock.advance(Duration::from_millis(2));
            Ok::<_, PassStop>(ControlFlow::<(), ()>::Break(()))
        })
        .unwrap();
    assert!(outcome.is_break());
    assert_eq!(record.running().len(), 0);
}

#[test]
fn a_neutral_stop_surfaces_a_real_record_clear_failure() {
    let host = host_over(FailingRecord {
        refuse_begin: false,
        refuse_end: true,
    });
    let pass = ScriptedPass::new(built_in("neutral-clear"), |_: &_| Ok(()));
    let failure = host
        .run_with(&pass, PassTrigger::Requested, |_| {
            Ok::<_, PassStop>(std::ops::ControlFlow::<(), ()>::Break(()))
        })
        .unwrap_err();
    assert!(matches!(
        failure.kind(),
        PassFailureKind::InFlightRecord(RecordError::ClearFailed { .. })
    ));
}

#[test]
fn a_clear_failure_precedes_a_deadline_reached_during_clearing() {
    use precision_clock::ManualClock;
    use std::time::Duration;

    #[derive(Debug)]
    struct ExpiringRecord(Arc<ManualClock>);

    impl InFlightRecord for ExpiringRecord {
        fn begin(&self, _: &PassIdentity) -> Result<(), RecordError> {
            Ok(())
        }
        fn end(&self, _: &PassIdentity) -> Result<(), RecordError> {
            self.0.advance(Duration::from_millis(2));
            Err(RecordError::clear_failed(io::Error::other("clear refused")))
        }
    }

    let clock = Arc::new(ManualClock::new());
    let host = PassHost::builder()
        .bounds(ResourceBounds::builder().pass_time_budget_ms(1).build())
        .selection(PassSelection::normal())
        .clock(clock.clone())
        .record(Arc::new(ExpiringRecord(clock)))
        .build();
    let pass = ScriptedPass::new(built_in("clear-first"), |_: &_| Ok(()));
    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();
    assert!(matches!(
        failure.kind(),
        PassFailureKind::InFlightRecord(RecordError::ClearFailed { .. })
    ));
}

#[test]
fn projection_runs_before_record_clear_and_preserves_later_healthy_runs() {
    use precision_pass_host::Pass;
    let (host, record) = plain_host();
    let pass = ScriptedPass::new(built_in("projected"), |_: &_| Ok(7));
    let projected = host
        .run_with(&pass, PassTrigger::Requested, |context| {
            let output = pass.run(context)?;
            assert_eq!(record.running(), [built_in("projected")]);
            Ok(output.map_continue(|value| value + 1))
        })
        .unwrap();
    assert_eq!(
        projected
            .continue_value()
            .expect("pass completed")
            .into_output(),
        8
    );
    assert_eq!(
        record.running(),
        [] as [precision_pass_host::PassIdentity; 0]
    );
    let refusal = host
        .run_with(
            &pass,
            PassTrigger::Requested,
            |_| -> Result<std::ops::ControlFlow<(), ()>, PassStop> {
                Err(PassStop::DeadlineReached)
            },
        )
        .unwrap_err();
    assert!(matches!(
        refusal.kind(),
        PassFailureKind::BudgetExceeded { .. }
    ));
    assert_eq!(
        record.running(),
        [] as [precision_pass_host::PassIdentity; 0]
    );
    assert_eq!(
        host.run(&pass, PassTrigger::Requested)
            .unwrap()
            .continue_value()
            .expect("pass completed")
            .into_output(),
        7
    );
}

#[test]
fn projection_refusal_and_record_clear_failure_remain_independent() {
    let host = host_over(FailingRecord {
        refuse_begin: false,
        refuse_end: true,
    });
    let pass = ScriptedPass::new(built_in("projected"), |_: &_| Ok(()));
    let failure = host
        .run_with(
            &pass,
            PassTrigger::Requested,
            |_| -> Result<std::ops::ControlFlow<(), ()>, PassStop> {
                Err(PassStop::DeadlineReached)
            },
        )
        .unwrap_err();
    assert!(matches!(
        failure.kind(),
        PassFailureKind::BudgetExceeded { .. }
    ));
    assert_clear_cause(&failure);
}

#[test]
fn the_record_is_clear_after_a_pass_panicked() {
    let (host, record) = plain_host();
    let pass = ScriptedPass::new(built_in("crashing"), |_: &_| -> Result<(), PassStop> {
        panic!("boom")
    });

    host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(record.running(), vec![]);
}

#[test]
fn the_record_is_clear_after_a_pass_stopped() {
    let (host, record) = plain_host();
    let pass = ScriptedPass::new(built_in("failing"), |_: &_| -> Result<(), PassStop> {
        Err(PassStop::DeadlineReached)
    });

    host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(record.running(), vec![]);
}

#[test]
fn a_pass_is_never_started_when_the_record_cannot_note_it() {
    let started = AtomicUsize::new(0);
    let host = host_over(FailingRecord {
        refuse_begin: true,
        refuse_end: false,
    });
    let pass = ScriptedPass::new(built_in("unguarded"), |_: &_| {
        started.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(failure.identity(), &built_in("unguarded"));
    let PassFailureKind::InFlightRecord(error) = failure.kind() else {
        panic!("a record failure is expected, got {failure:?}");
    };
    assert!(matches!(error, RecordError::WriteFailed { .. }));
    let cause = std::error::Error::source(error).map(ToString::to_string);
    assert_eq!(cause.as_deref(), Some("the disk is full"));
    assert_eq!(started.load(Ordering::SeqCst), 0);
}

#[test]
fn a_record_that_cannot_be_cleared_after_a_good_run_is_a_failure() {
    let host = host_over(FailingRecord {
        refuse_begin: false,
        refuse_end: true,
    });
    let pass = ScriptedPass::new(built_in("fine"), |_: &_| Ok(()));

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert!(matches!(
        failure.kind(),
        PassFailureKind::InFlightRecord(RecordError::ClearFailed { .. })
    ));
}

#[test]
fn a_record_that_cannot_be_cleared_after_a_panic_still_reports_the_panic() {
    let host = host_over(FailingRecord {
        refuse_begin: false,
        refuse_end: true,
    });
    let pass = ScriptedPass::new(built_in("crashing"), |_: &_| -> Result<(), PassStop> {
        panic!("boom")
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert!(matches!(failure.kind(), PassFailureKind::Panicked { .. }));
    assert_clear_cause(&failure);
}

fn assert_clear_cause(failure: &precision_pass_host::PassFailure) {
    use std::error::Error;
    let clear = failure
        .record_clear_failure()
        .expect("the independent clear failure is retained");
    assert!(matches!(clear, RecordError::ClearFailed { .. }));
    let native = clear.source().unwrap().downcast_ref::<io::Error>().unwrap();
    assert_eq!(native.kind(), io::ErrorKind::Other);
    assert_eq!(native.to_string(), "the disk is gone");
    assert!(failure.to_string().contains(&clear.to_string()));
    assert!(
        failure
            .source()
            .unwrap()
            .downcast_ref::<PassFailureKind>()
            .is_some()
    );
}

#[test]
fn deadline_and_resource_failures_retain_the_independent_clear_cause() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::error::Error;
    let host = host_over(FailingRecord {
        refuse_begin: false,
        refuse_end: true,
    });
    let deadline = ScriptedPass::new(built_in("failing"), |_: &_| -> Result<(), PassStop> {
        Err(PassStop::DeadlineReached)
    });
    let failure = host.run(&deadline, PassTrigger::Requested).unwrap_err();
    assert!(matches!(
        failure.kind(),
        PassFailureKind::BudgetExceeded { .. }
    ));
    assert_clear_cause(&failure);
    let limit = ResourceBounds::default().limit(ResourceBound::EntryCount);
    let resource = ScriptedPass::new(
        built_in("failing"),
        move |context: &precision_pass_host::PassContext| -> Result<(), PassStop> {
            context.check_bound(ResourceBound::EntryCount, limit + 1)?;
            Ok(())
        },
    )
    .declaring(
        [(
            ResourceBound::EntryCount,
            precision_resource_bounds::BoundRole::Attestation,
        )]
        .into_iter()
        .collect(),
    );
    let failure = host.run(&resource, PassTrigger::Requested).unwrap_err();
    assert!(matches!(
        failure.kind(),
        PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            ..
        }))
    ));
    assert_clear_cause(&failure);
    let stop = failure
        .kind()
        .source()
        .unwrap()
        .downcast_ref::<PassStop>()
        .unwrap();
    assert!(
        stop.source()
            .unwrap()
            .downcast_ref::<ResourceBoundError>()
            .is_some()
    );
}

#[test]
fn a_pass_the_process_died_in_stays_in_the_record_and_is_disabled_at_the_next_start() {
    // The process dies after `begin` and before `end`: the record is what the next start reads.
    let record = MemoryInFlightRecord::new();
    record.begin(&built_in("fatal")).unwrap();

    let next_start = PassSelection::normal().disabling_all(record.running());
    let host = PassHost::builder()
        .bounds(ResourceBounds::default())
        .selection(next_start)
        .record(Arc::new(MemoryInFlightRecord::new()))
        .build();
    let fatal = ScriptedPass::new(built_in("fatal"), |_: &_| Ok(()));
    let other = ScriptedPass::new(built_in("other"), |_: &_| Ok(()));

    let refused = host.run(&fatal, PassTrigger::Requested).unwrap_err();
    assert!(matches!(
        refused.kind(),
        PassFailureKind::NotAdmitted(precision_pass_host::PassRefusal::Disabled)
    ));
    assert!(
        host.run(&other, PassTrigger::Requested)
            .unwrap()
            .is_continue()
    );
}
