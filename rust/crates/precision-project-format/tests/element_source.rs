//! Untagged element source: the address form, the type form, and refusal of anything else.

#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::Element;
use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::Projection;

fn project_element(text: &str) -> Result<Projection, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document =
        SourceDocument::parse(text.as_bytes(), &memory).map_err(|error| format!("{error:?}"))?;
    // The result is consumed here: a refusal keeps its diagnostics charged for as long as it lives.
    let outcome = document
        .with_model::<Element, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .map_err(|error| format!("{error:?}"));
    assert_eq!(memory.retained_bytes(), 0);
    outcome
}

#[test]
fn the_address_form_and_the_type_form_both_project_completely() {
    let input = InputIdentity::from_digest([4; 32]);
    let address =
        format!(r#"{{"input":"{input}","address":{{"stage":"runtime_image","address":"4"}}}}"#);
    assert_eq!(project_element(&address).unwrap(), Projection::Completed);
    let type_id = format!(r#"{{"type_id":"{}"}}"#, InputIdentity::from_digest([5; 32]));
    assert_eq!(project_element(&type_id).unwrap(), Projection::Completed);
}

#[test]
fn an_object_matching_neither_form_is_refused() {
    assert!(project_element(r#"{"other":"1"}"#).is_err());
    assert!(project_element(r#"{"type_id":"not-an-identity"}"#).is_err());
}

#[test]
fn a_live_refusal_keeps_its_diagnostics_charged_and_releases_them_when_dropped() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"other":"1"}"#, &memory).unwrap();
    let refuse = || {
        document
            .with_model::<Element, Infallible>(&mut |_| {
                panic!("an element of neither form reached the visitor")
            })
            .unwrap_err()
    };
    let first = refuse();
    let one_refusal = memory.retained_bytes();
    assert!(
        one_refusal > 0,
        "the diagnostics of a live refusal are charged"
    );
    let second = refuse();
    let two_refusals = memory.retained_bytes();
    assert!(
        two_refusals > one_refusal,
        "each live refusal holds its own charge"
    );
    drop(first);
    assert!(memory.retained_bytes() < two_refusals);
    drop(second);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn stored_claim_replay_keeps_both_element_diagnostics_and_their_original_owner() {
    use precision_claims::{Claim, ClaimContent};
    use precision_project_format::ModelSourceError;
    use precision_wire_model::{
        ModelProjectionError, SourceDiagnosticFinalizationError, SourceModel,
    };

    type ElementFailure = <Element as SourceModel>::Error;
    type ContentFailure = <ClaimContent as SourceModel>::Error;
    type ClaimFailure = <Claim as SourceModel>::Error;

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"other":"1"}"#, &memory).unwrap();
    let ModelSourceError::Domain { source } = document
        .with_model::<Element, Infallible>(&mut |_| panic!("invalid element reached the visitor"))
        .unwrap_err()
    else {
        panic!("expected the original element refusal")
    };
    let retained = memory.retained_bytes();
    assert!(retained > 0);
    let class = Element::classify_source_failure(&source);
    let mut wrapped = None;
    let measured = allocation_counter::measure(|| {
        let content = ContentFailure::stored_element(source).at_stored_member(1);
        wrapped = Some(ClaimFailure::stored_content(content).at_stored_member(0));
    });
    let mut failure = wrapped.unwrap();
    let wrappers = size_of::<ModelProjectionError<ElementFailure>>()
        + size_of::<ModelProjectionError<ContentFailure>>();
    assert!(measured.bytes_total <= wrappers as u64, "{measured:?}");
    assert_eq!(memory.retained_bytes(), retained);
    assert_eq!(Claim::classify_source_failure(&failure), class);

    let mut first = None;
    let stopped = Claim::visit_source_failure_diagnostics(&mut failure, &mut |lease| {
        assert!(first.replace(lease).is_none());
        Ok(ControlFlow::Break(()))
    })
    .unwrap();
    assert!(stopped.is_break());
    let first = first.expect("the first alternative holds a diagnostic");
    let retry = Claim::visit_source_failure_diagnostics(&mut failure, &mut |_| {
        panic!("the original lease is still outstanding")
    });
    assert!(matches!(
        retry,
        Err(SourceDiagnosticFinalizationError::SharedOwner)
    ));
    drop(first);

    let mut visits = 0;
    let completed = Claim::visit_source_failure_diagnostics(&mut failure, &mut |_| {
        visits += 1;
        Ok(ControlFlow::Continue(()))
    })
    .unwrap();
    assert!(completed.is_continue());
    assert_eq!(visits, 2);
    assert_eq!(memory.retained_bytes(), retained);
    drop(failure);
    assert_eq!(memory.retained_bytes(), 0);
}
