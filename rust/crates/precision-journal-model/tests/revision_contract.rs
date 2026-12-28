//! Coherent revision metadata and canonical sequence wire contracts.

use precision_binary_model::InputIdentity;
use precision_journal_model::{AnalysisRevision, Sequence};

fn examined_revision() -> AnalysisRevision {
    AnalysisRevision::builder()
        .canonical(Sequence::new(u64::MAX))
        .incarnation(InputIdentity::of_content(b"store incarnation"))
        .derived(Sequence::new(1))
        .view(InputIdentity::of_content(b"selected analysis view"))
        .build()
}

#[test]
fn incomplete_revision_metadata_cannot_invent_a_coherence_axis() {
    let complete = serde_json::to_value(examined_revision()).unwrap();
    for axis in ["canonical", "incarnation", "derived", "view"] {
        let mut incomplete = complete.clone();
        incomplete.as_object_mut().unwrap().remove(axis);
        assert!(serde_json::from_value::<AnalysisRevision>(incomplete).is_err());
    }
    let mut extra = complete;
    extra["unexamined_epoch"] = serde_json::json!(0);
    assert!(serde_json::from_value::<AnalysisRevision>(extra).is_err());
}

#[test]
fn a_revision_preserves_exact_decimal_sequences_and_distinct_identities() {
    let examined = examined_revision();
    let wire = serde_json::to_value(examined).unwrap();
    assert_eq!(wire["canonical"], "18446744073709551615");
    assert_eq!(wire["derived"], "1");
    assert_ne!(wire["incarnation"], wire["view"]);
    assert_eq!(
        serde_json::from_value::<AnalysisRevision>(wire).unwrap(),
        examined
    );
}
