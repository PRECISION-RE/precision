//! A pass that panics or fails does so alone, with a typed failure carrying its identity.

use std::panic::panic_any;

use precision_pass_host::{PassFailureKind, PassStop, PassTrigger};
use precision_resource_bounds::{ResourceBound, ResourceBoundError};

use crate::common::{ScriptedPass, built_in, plain_host};

const PANIC_TEXT: &str = "the pass lost its footing";

#[test]
fn a_pass_that_returns_gives_its_output_under_its_identity() {
    let (host, _) = plain_host();
    let pass = ScriptedPass::new(built_in("linear-disassembly"), |_: &_| Ok(7_u32));

    let report = host
        .run(&pass, PassTrigger::Requested)
        .unwrap()
        .continue_value()
        .expect("pass completed");

    assert_eq!(report.identity(), &built_in("linear-disassembly"));
    assert_eq!(*report.output(), 7);
}

#[test]
fn a_pass_that_panics_fails_with_its_identity_and_the_text_of_the_panic() {
    let (host, _) = plain_host();
    let pass = ScriptedPass::new(built_in("crashing"), |_: &_| -> Result<(), PassStop> {
        panic!("{PANIC_TEXT}")
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(failure.identity(), &built_in("crashing"));
    assert!(
        matches!(failure.kind(), PassFailureKind::Panicked { message } if message == PANIC_TEXT),
        "{failure}"
    );
}

#[test]
fn a_panic_with_a_literal_text_is_reported_with_that_text() {
    let (host, _) = plain_host();
    let pass = ScriptedPass::new(built_in("crashing"), |_: &_| -> Result<(), PassStop> {
        panic!("a literal")
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert!(
        matches!(failure.kind(), PassFailureKind::Panicked { message } if message == "a literal"),
        "{failure}"
    );
}

#[test]
fn a_panic_that_carries_no_text_is_still_contained_and_reported() {
    let (host, _) = plain_host();
    let pass = ScriptedPass::new(built_in("crashing"), |_: &_| -> Result<(), PassStop> {
        panic_any(42_u32)
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(failure.identity(), &built_in("crashing"));
    assert!(
        matches!(failure.kind(), PassFailureKind::Panicked { .. }),
        "{failure}"
    );
}

#[test]
fn the_host_runs_the_next_pass_after_one_panicked() {
    let (host, _) = plain_host();
    let crashing = ScriptedPass::new(built_in("crashing"), |_: &_| -> Result<(), PassStop> {
        panic!("{PANIC_TEXT}")
    });
    let healthy = ScriptedPass::new(built_in("healthy"), |_: &_| Ok("done"));

    let first = host.run(&crashing, PassTrigger::Requested);
    let second = host.run(&healthy, PassTrigger::Requested);

    assert!(first.is_err());
    assert_eq!(
        *second
            .unwrap()
            .continue_value()
            .expect("pass completed")
            .output(),
        "done"
    );
}

#[test]
fn a_pass_that_reaches_a_bound_stops_naming_the_bound_and_its_identity() {
    let (host, _) = plain_host();
    let limit =
        precision_resource_bounds::ResourceBounds::default().limit(ResourceBound::PassMemory);
    let pass = ScriptedPass::new(built_in("greedy"), move |context: &_| {
        context.check_bound(ResourceBound::PassMemory, limit + 1)
    })
    .declaring(
        [(
            ResourceBound::PassMemory,
            precision_resource_bounds::BoundRole::Attestation,
        )]
        .into_iter()
        .collect(),
    );

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(failure.identity(), &built_in("greedy"));
    assert!(
        matches!(
            failure.kind(),
            PassFailureKind::Stopped(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            }))
        ),
        "{failure}"
    );
}

#[test]
fn a_pass_that_fails_on_its_own_stops_with_its_error() {
    let (host, _) = plain_host();
    let pass = ScriptedPass::new(built_in("failing"), |_: &_| -> Result<(), PassStop> {
        Err(PassStop::failed(std::fmt::Error))
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert!(
        matches!(
            failure.kind(),
            PassFailureKind::Stopped(PassStop::Failed(_))
        ),
        "{failure}"
    );
}

#[test]
fn the_message_of_a_failure_names_the_pass() {
    let (host, _) = plain_host();
    let pass = ScriptedPass::new(built_in("crashing"), |_: &_| -> Result<(), PassStop> {
        panic!("{PANIC_TEXT}")
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(
        failure.to_string(),
        format!("built-in pass crashing failed: panicked: {PANIC_TEXT}")
    );
}
