//! A reference to examined namespace evidence keeps its semantic key, its realisation and its view as history.

use precision_binary_model::InputIdentity;
use precision_claims::{
    EvidenceAddress, EvidenceDigest, ExaminedNamespaceReference, NamespaceId, RealisationDigest,
};
use precision_journal_model::{AnalysisRevision, Sequence};

fn revision(view: &[u8]) -> AnalysisRevision {
    AnalysisRevision::builder()
        .canonical(Sequence::NONE)
        .incarnation(InputIdentity::of_content(b"reference-test-store"))
        .derived(Sequence::NONE)
        .view(InputIdentity::of_content(view))
        .build()
}

fn reference(realisation: &[u8], view: &[u8]) -> ExaminedNamespaceReference {
    ExaminedNamespaceReference::builder()
        .namespace(NamespaceId::new(InputIdentity::of_content(
            b"semantic-namespace",
        )))
        .digest(EvidenceDigest::new(InputIdentity::of_content(
            b"examined-content",
        )))
        .realisation(RealisationDigest::new(InputIdentity::of_content(
            realisation,
        )))
        .read_revision(revision(view))
        .address(EvidenceAddress::new(InputIdentity::of_content(
            b"stored-bytes",
        )))
        .build()
}

#[test]
fn a_stored_reference_keeps_its_realisation_and_view_as_history() {
    let original = reference(b"realisation-before-rebuild", b"view-at-review");
    let wire = serde_json::to_vec(&original).unwrap();
    let decoded: ExaminedNamespaceReference = serde_json::from_slice(&wire).unwrap();
    assert_eq!(decoded, original);
    assert_eq!(decoded.realisation, original.realisation);
    assert_eq!(decoded.read_revision, original.read_revision);
}

#[test]
fn a_reference_with_a_different_realisation_is_a_different_record_under_the_same_key() {
    let before = reference(b"realisation-before-rebuild", b"view-at-review");
    let after = reference(b"realisation-after-rebuild", b"view-at-review");
    assert_eq!(before.namespace, after.namespace);
    assert_ne!(before.realisation, after.realisation);
    assert_ne!(before, after);
}

#[test]
fn a_reference_refuses_an_unknown_field() {
    let original = reference(b"realisation", b"view");
    let mut value = serde_json::to_value(&original).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .insert("unexpected".to_owned(), serde_json::json!(1));
    assert!(serde_json::from_value::<ExaminedNamespaceReference>(value).is_err());
}

#[test]
fn the_digest_newtypes_return_the_identity_they_wrap() {
    let identity = InputIdentity::of_content(b"same bytes");
    assert_eq!(EvidenceAddress::new(identity).identity(), identity);
    assert_eq!(EvidenceDigest::new(identity).identity(), identity);
    assert_eq!(RealisationDigest::new(identity).identity(), identity);
}
