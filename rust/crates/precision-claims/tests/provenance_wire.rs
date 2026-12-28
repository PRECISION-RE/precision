//! Complete causal provenance and disputed-member structural traversal.

use precision_binary_model::{FileOffset, ImageStage, InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    ClaimStatus, ConflictMember, CrossReference, CrossReferenceKind, EvidenceClass, ImageAnchor,
    SourceClass,
};

mod wire_support;
use wire_support::assert_root;

#[test]
fn every_source_evidence_and_status_keeps_its_actual_stable_name() {
    for source in SourceClass::ALL {
        let expected = serde_json::Value::String(source.name().into());
        assert_eq!(serde_json::to_value(source).unwrap(), expected);
        assert_root(&source.wire_view(), &expected);
    }
    for evidence in [
        EvidenceClass::Exact,
        EvidenceClass::Reanchored,
        EvidenceClass::Unanchored,
    ] {
        let expected = serde_json::Value::String(evidence.name().into());
        assert_eq!(serde_json::to_value(evidence).unwrap(), expected);
        assert_root(&evidence.wire_view(), &expected);
    }
    for (status, name) in [
        (ClaimStatus::Active, "active"),
        (ClaimStatus::Retracted, "retracted"),
    ] {
        let expected = serde_json::Value::String(name.into());
        assert_eq!(serde_json::to_value(status).unwrap(), expected);
        assert_root(&status.wire_view(), &expected);
    }
}

#[test]
fn image_anchors_and_every_disputed_member_keep_full_identity_and_stage() {
    for stage in [ImageStage::FileImage, ImageStage::RuntimeImage] {
        let anchor = ImageAnchor::builder()
            .input(InputIdentity::from_digest([255; 32]))
            .stage(stage)
            .build();
        let expected = serde_json::to_value(anchor).unwrap();
        for _ in 0..2 {
            assert_root(&anchor.wire_view(), &expected);
        }
        assert_eq!(
            serde_json::from_value::<ImageAnchor>(expected).unwrap(),
            anchor
        );
    }
    for target in [
        StageAddress::FileImage(FileOffset::new(u64::MAX)),
        StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
    ] {
        let mut members = vec![
            ConflictMember::CallTarget { target },
            ConflictMember::SwitchTarget { target },
        ];
        for kind in CrossReferenceKind::ALL {
            members.push(ConflictMember::CrossReference {
                reference: CrossReference::builder().target(target).kind(kind).build(),
            });
        }
        for member in members {
            let expected = serde_json::to_value(member).unwrap();
            for _ in 0..2 {
                assert_root(&member.wire_view(), &expected);
            }
            assert_eq!(
                serde_json::from_value::<ConflictMember>(expected).unwrap(),
                member
            );
        }
    }
}
