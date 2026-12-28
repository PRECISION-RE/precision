//! The selection decides which passes the host runs; a pass it refuses never starts.

use std::sync::atomic::{AtomicUsize, Ordering};

use precision_pass_host::{PassFailureKind, PassRefusal, PassSelection, PassTrigger};
use precision_resource_bounds::ResourceBounds;

use crate::common::{ScriptedPass, built_in, extension, host};

fn refusal_of(
    selection: PassSelection,
    identity: precision_pass_host::PassIdentity,
    trigger: PassTrigger,
) -> Option<PassRefusal> {
    let (host, _) = host(ResourceBounds::default(), selection);
    let pass = ScriptedPass::new(identity, |_: &_| Ok(()));
    match host.run(&pass, trigger) {
        Ok(std::ops::ControlFlow::Continue(_)) => None,
        Ok(std::ops::ControlFlow::Break(())) => panic!("pass stopped"),
        Err(failure) => match failure.kind() {
            PassFailureKind::NotAdmitted(refusal) => Some(*refusal),
            other => panic!("unexpected failure: {other}"),
        },
    }
}

#[test]
fn the_normal_selection_admits_every_pass_however_it_starts() {
    for identity in [built_in("a"), extension("a")] {
        for trigger in [PassTrigger::Requested, PassTrigger::Automatic] {
            assert_eq!(
                refusal_of(PassSelection::normal(), identity.clone(), trigger),
                None
            );
        }
    }
}

#[test]
fn a_disabled_pass_is_refused_and_never_started() {
    let started = AtomicUsize::new(0);
    let selection = PassSelection::normal().disabling(built_in("suspect"));
    let (host, record) = host(ResourceBounds::default(), selection);
    let pass = ScriptedPass::new(built_in("suspect"), |_: &_| {
        started.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();

    assert_eq!(failure.identity(), &built_in("suspect"));
    assert!(matches!(
        failure.kind(),
        PassFailureKind::NotAdmitted(PassRefusal::Disabled)
    ));
    assert_eq!(started.load(Ordering::SeqCst), 0);
    assert_eq!(record.running(), vec![]);
}

#[test]
fn disabling_an_extension_pass_leaves_the_built_in_pass_of_the_same_name_running() {
    let selection = PassSelection::normal().disabling(extension("same-name"));

    assert_eq!(
        refusal_of(
            selection.clone(),
            extension("same-name"),
            PassTrigger::Requested
        ),
        Some(PassRefusal::Disabled)
    );
    assert_eq!(
        refusal_of(selection, built_in("same-name"), PassTrigger::Requested),
        None
    );
}

#[test]
fn disabling_all_disables_each_identity_given() {
    let selection = PassSelection::normal().disabling_all([built_in("first"), extension("second")]);

    for identity in [built_in("first"), extension("second")] {
        assert_eq!(
            refusal_of(selection.clone(), identity, PassTrigger::Requested),
            Some(PassRefusal::Disabled)
        );
    }
    assert_eq!(selection.disabled().count(), 2);
}

#[test]
fn safe_mode_admits_a_built_in_pass_a_client_requested() {
    assert_eq!(
        refusal_of(
            PassSelection::safe_mode(),
            built_in("linear-disassembly"),
            PassTrigger::Requested
        ),
        None
    );
}

#[test]
fn safe_mode_refuses_an_extension_pass() {
    assert_eq!(
        refusal_of(
            PassSelection::safe_mode(),
            extension("vendor-pass"),
            PassTrigger::Requested
        ),
        Some(PassRefusal::ExtensionInSafeMode)
    );
}

#[test]
fn safe_mode_starts_no_automatic_analysis() {
    assert_eq!(
        refusal_of(
            PassSelection::safe_mode(),
            built_in("linear-disassembly"),
            PassTrigger::Automatic
        ),
        Some(PassRefusal::AutomaticInSafeMode)
    );
}

#[test]
fn the_disabled_set_applies_in_safe_mode_too() {
    let selection = PassSelection::safe_mode().disabling(built_in("suspect"));

    assert!(selection.is_safe_mode());
    assert_eq!(
        refusal_of(selection, built_in("suspect"), PassTrigger::Requested),
        Some(PassRefusal::Disabled)
    );
}

#[test]
fn a_disabled_extension_in_safe_mode_is_reported_as_disabled() {
    let selection = PassSelection::safe_mode().disabling(extension("suspect"));

    assert_eq!(
        refusal_of(selection, extension("suspect"), PassTrigger::Automatic),
        Some(PassRefusal::Disabled)
    );
}

#[test]
fn the_normal_selection_is_not_safe_mode() {
    assert!(!PassSelection::normal().is_safe_mode());
}
