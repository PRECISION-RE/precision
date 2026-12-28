//! Complete coherent revision identity and canonical sequence fields.

use precision_binary_model::InputIdentity;
use precision_claims::{
    EvidenceAddress, EvidenceDigest, ExaminedNamespaceReference, NamespaceId, RealisationDigest,
};
use precision_journal_model::{AnalysisRevision, Sequence};

mod wire_support;
use wire_support::assert_root;

#[test]
fn examined_references_retain_every_distinct_identity_and_history_field() {
    let reference = ExaminedNamespaceReference::builder()
        .namespace(NamespaceId::new(InputIdentity::from_digest([1; 32])))
        .digest(EvidenceDigest::new(InputIdentity::from_digest([2; 32])))
        .realisation(RealisationDigest::new(InputIdentity::from_digest([3; 32])))
        .read_revision(
            AnalysisRevision::builder()
                .canonical(Sequence::NONE)
                .derived(Sequence::new(u64::MAX))
                .incarnation(InputIdentity::from_digest([4; 32]))
                .view(InputIdentity::from_digest([5; 32]))
                .build(),
        )
        .address(EvidenceAddress::new(InputIdentity::from_digest([6; 32])))
        .build();
    let expected = serde_json::json!({
        "namespace": "01".repeat(32), "digest": "02".repeat(32),
        "realisation": "03".repeat(32), "address": "06".repeat(32),
        "read_revision": {"canonical":"0", "derived":u64::MAX.to_string(),
            "incarnation":"04".repeat(32), "view":"05".repeat(32)},
    });
    assert_eq!(serde_json::to_value(&reference).unwrap(), expected);
    for _ in 0..2 {
        assert_root(&reference.wire_view(), &expected);
    }
    assert_eq!(
        serde_json::from_value::<ExaminedNamespaceReference>(expected).unwrap(),
        reference
    );
}

#[test]
fn coherent_revisions_preserve_both_counters_incarnation_and_complete_view() {
    let incarnation = InputIdentity::from_digest([1; 32]);
    let view = InputIdentity::from_digest([255; 32]);
    for canonical in [0, 1, u64::MAX] {
        for derived in [0, 1, u64::MAX] {
            let revision = AnalysisRevision::builder()
                .canonical(Sequence::new(canonical))
                .incarnation(incarnation)
                .derived(Sequence::new(derived))
                .view(view)
                .build();
            let expected = serde_json::json!({
                "canonical": canonical.to_string(), "incarnation": "01".repeat(32),
                "derived": derived.to_string(), "view": "ff".repeat(32),
            });
            assert_eq!(serde_json::to_value(revision).unwrap(), expected);
            for _ in 0..2 {
                assert_root(&revision.wire_view(), &expected);
            }
            assert_eq!(
                serde_json::from_value::<AnalysisRevision>(expected).unwrap(),
                revision
            );
        }
    }
}
