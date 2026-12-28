//! Full actual fact-value alternatives and nested traversal contracts.

use precision_claims::{FactKind, FactValue};
use std::collections::BTreeSet;

mod fact_fixtures;
mod wire_support;
use wire_support::assert_root;

#[test]
fn every_fact_kind_preserves_complete_declared_nested_representation() {
    let values = fact_fixtures::values().unwrap();
    assert_eq!(
        values.iter().map(FactValue::kind).collect::<BTreeSet<_>>(),
        FactKind::ALL.into_iter().collect()
    );
    for value in values {
        let expected = serde_json::to_value(&value).unwrap();
        for _ in 0..2 {
            assert_root(&value.wire_view(), &expected);
        }
        assert_eq!(
            serde_json::from_value::<FactValue>(expected).unwrap(),
            value
        );
    }
}
