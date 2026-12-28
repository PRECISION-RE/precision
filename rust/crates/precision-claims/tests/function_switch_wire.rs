//! Actual normalized function coverage and checked switch traversal.

use precision_binary_model::{ByteCount, FileOffset, StageAddress, StageRange, VirtualAddress};
use precision_claims::{
    CrossReference, CrossReferenceKind, FunctionBody, FunctionBodyError, Membership, NameRole,
    ReferenceAssertion, ReturnBehavior, SwitchEntryEncoding, SwitchLayout,
};

mod wire_support;
use wire_support::assert_root;

#[test]
fn function_body_keeps_normalized_nonempty_ranges_and_exact_wire_members() {
    let first = StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(0)), 2).unwrap();
    let adjacent = StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(2)), 2).unwrap();
    let separate = StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(9)), 2).unwrap();
    let body = FunctionBody::new(vec![separate, adjacent, first, adjacent]).unwrap();
    assert_eq!(
        body.ranges().copied().collect::<Vec<_>>(),
        [
            StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(0)), 4).unwrap(),
            separate,
        ]
    );
    let expected = serde_json::json!({"ranges":[
        {"stage":"runtime_image","range":{"start":"0","length":"4"}},
        {"stage":"runtime_image","range":{"start":"9","length":"2"}},
    ]});
    assert_eq!(serde_json::to_value(&body).unwrap(), expected);
    assert_eq!(
        format!("{body:?}"),
        format!(
            "FunctionBody {{ ranges: {:?} }}",
            nonempty::NonEmpty {
                head: StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(0)), 4)
                    .unwrap(),
                tail: vec![separate],
            }
        )
    );
    for _ in 0..2 {
        assert_root(&body, &expected);
    }
    assert!(
        body.validate_entry(StageAddress::RuntimeImage(VirtualAddress::new(0)))
            .is_ok()
    );
    assert!(matches!(
        body.validate_entry(StageAddress::RuntimeImage(VirtualAddress::new(5))),
        Err(FunctionBodyError::EntryOutside { .. })
    ));
    let decoded: FunctionBody = serde_json::from_value(expected).unwrap();
    assert_eq!(decoded, body);
    assert!(serde_json::from_str::<FunctionBody>(r#"{"ranges":[]}"#).is_err());
    assert!(serde_json::from_str::<FunctionBody>(r#"{"ranges":[],"extra":true}"#).is_err());
    assert!(matches!(
        FunctionBody::new(Vec::new()),
        Err(FunctionBodyError::Empty)
    ));
    let file = StageRange::new(StageAddress::FileImage(FileOffset::new(0)), 1).unwrap();
    assert!(matches!(
        FunctionBody::new(vec![first, file]),
        Err(FunctionBodyError::MixedStages { .. })
    ));
}

#[test]
fn switch_layout_keeps_all_fields_and_both_actual_stage_and_encoding_variants() {
    for start in [
        StageAddress::FileImage(FileOffset::new(0)),
        StageAddress::RuntimeImage(VirtualAddress::new(0)),
    ] {
        let storage = StageRange::new(start, 16).unwrap();
        for encoding in [
            SwitchEntryEncoding::Absolute {},
            SwitchEntryEncoding::Relative { base: start },
        ] {
            for entry_size in [1, 2, 8, 16] {
                let layout = SwitchLayout::builder()
                    .storage(storage)
                    .entry_size(ByteCount::new(entry_size))
                    .encoding(encoding)
                    .build()
                    .unwrap();
                let expected = serde_json::to_value(layout).unwrap();
                assert_eq!(
                    format!("{layout:?}"),
                    format!(
                        "SwitchLayout {{ storage: {storage:?}, entry_size: {:?}, encoding: {encoding:?} }}",
                        ByteCount::new(entry_size)
                    )
                );
                for _ in 0..2 {
                    assert_root(&layout, &expected);
                }
                assert_eq!(layout.entry_count(), 16 / entry_size);
                assert!(layout.validate_dispatch(start).is_ok());
                assert_eq!(
                    serde_json::from_value::<SwitchLayout>(expected).unwrap(),
                    layout
                );
            }
        }
    }
}

#[test]
fn related_fact_members_keep_all_actual_relation_membership_name_and_return_variants() {
    for kind in CrossReferenceKind::ALL {
        for membership in [Membership::Included, Membership::Excluded] {
            let assertion = ReferenceAssertion::builder()
                .reference(
                    CrossReference::builder()
                        .target(StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)))
                        .kind(kind)
                        .build(),
                )
                .membership(membership)
                .build();
            assert_root(
                &assertion.wire_view(),
                &serde_json::to_value(assertion).unwrap(),
            );
        }
    }
    for role in [NameRole::Primary, NameRole::Alias] {
        assert_root(&role.wire_view(), &serde_json::to_value(role).unwrap());
    }
    for behavior in [ReturnBehavior::Returns, ReturnBehavior::DoesNotReturn] {
        assert_root(
            &behavior.wire_view(),
            &serde_json::to_value(behavior).unwrap(),
        );
    }
}
