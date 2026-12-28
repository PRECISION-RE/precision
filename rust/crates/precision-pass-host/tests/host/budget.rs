//! A pass that spends more time than its budget fails alone, whether it observes the deadline or not.
//! Time moves only when a test advances its clock, so every expiry is decided by the test.

use std::sync::Arc;
use std::time::Duration;

use precision_clock::{Clock, ManualClock};
use precision_pass_host::{PassContext, PassFailureKind, PassSelection, PassStop, PassTrigger};

use crate::common::{ScriptedPass, bounds_with_budget_ms, built_in, host, host_with_clock};

const BUDGET_MS: u64 = 40;
const OVERRUN: Duration = Duration::from_millis(120);
const TICK: Duration = Duration::from_millis(10);
const GENEROUS_BUDGET_MS: u64 = 60_000;

#[test]
fn a_pass_that_observes_its_deadline_stops_with_the_budget_error_and_its_identity() {
    let clock = Arc::new(ManualClock::new());
    let (host, _) = host_with_clock(
        bounds_with_budget_ms(BUDGET_MS),
        PassSelection::normal(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let pass = ScriptedPass::new(
        built_in("endless"),
        move |context: &PassContext| -> Result<(), PassStop> {
            loop {
                clock.advance(TICK);
                context.checkpoint()?;
            }
        },
    );

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(failure.identity(), &built_in("endless"));
    assert!(
        matches!(
            failure.kind(),
            PassFailureKind::BudgetExceeded { budget, elapsed }
                if *budget == Duration::from_millis(BUDGET_MS)
                    && *elapsed == Duration::from_millis(BUDGET_MS)
        ),
        "{failure}"
    );
}

#[test]
fn a_pass_that_never_observes_its_deadline_is_reported_over_budget_when_it_returns() {
    let clock = Arc::new(ManualClock::new());
    let (host, _) = host_with_clock(
        bounds_with_budget_ms(BUDGET_MS),
        PassSelection::normal(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let pass = ScriptedPass::new(built_in("oblivious"), move |_: &_| {
        clock.advance(OVERRUN);
        Ok("late")
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(failure.identity(), &built_in("oblivious"));
    assert!(
        matches!(failure.kind(), PassFailureKind::BudgetExceeded { .. }),
        "{failure}"
    );
}

#[test]
fn a_pass_over_budget_fails_alone_and_the_next_pass_runs() {
    let clock = Arc::new(ManualClock::new());
    let (host, _) = host_with_clock(
        bounds_with_budget_ms(BUDGET_MS),
        PassSelection::normal(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let slow_clock = Arc::clone(&clock);
    let slow = ScriptedPass::new(built_in("slow"), move |_: &_| {
        slow_clock.advance(OVERRUN);
        Ok(())
    });
    let quick = ScriptedPass::new(built_in("quick"), |_: &_| Ok("fast"));

    let first = host.run(&slow, PassTrigger::Requested);
    let second = host.run(&quick, PassTrigger::Requested);

    assert!(first.is_err());
    assert_eq!(
        *second
            .unwrap()
            .continue_value()
            .expect("pass completed")
            .output(),
        "fast"
    );
}

#[test]
fn the_deadline_of_one_run_does_not_carry_over_to_the_next() {
    let clock = Arc::new(ManualClock::new());
    let (host, _) = host_with_clock(
        bounds_with_budget_ms(BUDGET_MS),
        PassSelection::normal(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let pass = ScriptedPass::new(built_in("short"), |context: &_| {
        context.checkpoint()?;
        Ok(())
    });
    clock.advance(OVERRUN);

    assert!(
        host.run(&pass, PassTrigger::Requested)
            .unwrap()
            .is_continue()
    );
    clock.advance(OVERRUN);
    assert!(
        host.run(&pass, PassTrigger::Requested)
            .unwrap()
            .is_continue()
    );
}

#[test]
fn a_pass_within_its_budget_reports_the_time_it_took() {
    let clock = Arc::new(ManualClock::new());
    let (host, _) = host_with_clock(
        bounds_with_budget_ms(GENEROUS_BUDGET_MS),
        PassSelection::normal(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let pass = ScriptedPass::new(built_in("short"), move |context: &_| {
        clock.advance(TICK);
        context.checkpoint()?;
        Ok(1_u8)
    });

    let report = host
        .run(&pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    assert_eq!(report.elapsed(), TICK);
}

#[test]
fn a_budget_of_zero_is_spent_at_the_first_checkpoint() {
    let (host, _) = host(bounds_with_budget_ms(0), PassSelection::normal());
    let pass = ScriptedPass::new(built_in("none"), |context: &_| {
        context.checkpoint()?;
        Ok(())
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert!(matches!(
        failure.kind(),
        PassFailureKind::BudgetExceeded { .. }
    ));
}
