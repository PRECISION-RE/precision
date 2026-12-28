//! The claims of one element, read through the element index, equal the filtered full scan of the retained claims.

use super::support::{call_then_memory_code, publish_unselected};
use crate::common::Project;

#[test]
fn claims_of_an_element_through_the_index_equal_the_filtered_full_scan() {
    let project = Project::new();
    publish_unselected(&project.journal, &call_then_memory_code());
    publish_unselected(&project.journal, &[0x90, 0xc3]);
    publish_unselected(&project.journal, &[0x90, 0x90, 0xc3]);
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let all = snapshot
        .retained_claims()
        .unwrap()
        .continue_value()
        .expect("claims completed");
    assert!(
        !all.is_empty(),
        "the fixtures must publish claims, or the comparison is vacuous"
    );
    for claim in &all {
        let element = claim.content().element();
        let expected: Vec<_> = all
            .iter()
            .filter(|candidate| candidate.content().element() == element)
            .cloned()
            .collect();
        assert_eq!(
            snapshot.claims_of_element(&element).unwrap(),
            std::ops::ControlFlow::Continue(expected)
        );
    }
}
