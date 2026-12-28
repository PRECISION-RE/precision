//! Actual generic set assertion traversal and normalization.

use std::collections::BTreeSet;

use precision_binary_model::{FileOffset, StageAddress, VirtualAddress};
use precision_claims::{SetAssertion, SetExtent};

mod wire_support;
use wire_support::assert_root;

#[test]
fn generic_set_views_preserve_complete_retained_members_and_extent() {
    for extent in [SetExtent::Open, SetExtent::Closed] {
        for members in [
            BTreeSet::new(),
            BTreeSet::from([
                StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
                StageAddress::FileImage(FileOffset::new(0)),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ]),
        ] {
            let assertion = SetAssertion::builder()
                .members(members)
                .extent(extent)
                .build();
            for _ in 0..2 {
                assert_root(
                    &assertion.wire_view(),
                    &serde_json::to_value(&assertion).unwrap(),
                );
            }
        }
    }
    let assertion: SetAssertion<u32> =
        serde_json::from_str(r#"{"members":[9,7,9],"extent":"open"}"#).unwrap();
    assert_eq!(assertion.members(), [7, 9]);
    assert_root(
        &assertion,
        &serde_json::json!({"members":[7,9],"extent":"open"}),
    );
}
