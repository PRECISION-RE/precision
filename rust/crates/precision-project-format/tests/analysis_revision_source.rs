//! Analysis revision source validation through the document entrance: members, spellings and order.

#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_journal_model::AnalysisRevision;
use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::Projection;

fn revision_text(members: &str) -> String {
    format!("{{{members}}}")
}

fn project_revision(text: &str) -> Result<Projection, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document =
        SourceDocument::parse(text.as_bytes(), &memory).map_err(|error| format!("{error:?}"))?;
    let outcome =
        document.with_model::<AnalysisRevision, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    assert_eq!(memory.retained_bytes(), 0);
    outcome.map_err(|error| format!("{error:?}"))
}

#[test]
fn a_complete_revision_projects_completely() {
    let incarnation = InputIdentity::from_digest([1; 32]);
    let view = InputIdentity::from_digest([2; 32]);
    let text = revision_text(&format!(
        r#""canonical":"7","incarnation":"{incarnation}","derived":"9","view":"{view}""#
    ));
    assert_eq!(project_revision(&text).unwrap(), Projection::Completed);
}

#[test]
fn a_missing_or_repeated_or_unknown_member_is_refused() {
    let incarnation = InputIdentity::from_digest([1; 32]);
    let view = InputIdentity::from_digest([2; 32]);
    let missing = revision_text(&format!(
        r#""canonical":"7","incarnation":"{incarnation}","derived":"9""#
    ));
    assert!(project_revision(&missing).is_err());
    let repeated = revision_text(&format!(
        r#""canonical":"7","canonical":"8","incarnation":"{incarnation}","derived":"9","view":"{view}""#
    ));
    assert!(project_revision(&repeated).is_err());
    let unknown = revision_text(&format!(
        r#""canonical":"7","incarnation":"{incarnation}","derived":"9","view":"{view}","extra":"1""#
    ));
    assert!(project_revision(&unknown).is_err());
}

#[test]
fn a_leading_zero_sequence_is_refused() {
    let incarnation = InputIdentity::from_digest([1; 32]);
    let view = InputIdentity::from_digest([2; 32]);
    let text = revision_text(&format!(
        r#""canonical":"07","incarnation":"{incarnation}","derived":"9","view":"{view}""#
    ));
    assert!(project_revision(&text).is_err());
}
