//! A page can return claims when the complete stored namespace exceeds the pass memory limit.

use super::super::support::{counting_parts, open};
use super::large_fixture::chained_code;
use crate::support::{Workspace, human};
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

/// Pass memory, in bytes, between one claim page and the full stored namespace.
const PASS_MEMORY_BYTES: u64 = 4096;

#[test]
fn a_claim_page_is_admitted_below_the_namespace_retained_memory() {
    let workspace = Workspace::new();
    let who = human("native-pages", "alice");
    let namespace = {
        let operations = open(
            &workspace,
            counting_parts(&Arc::new(AtomicUsize::new(0))),
            ResourceBounds::default(),
        );
        let (path, _) = workspace.write_image_with_code("paged-memory.exe", &chained_code(8));
        let input = operations
            .load_input(&path, &who)
            .unwrap()
            .continue_value()
            .expect("input loading must complete")
            .image()
            .identity();
        let produced = operations
            .produce_native(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("native production must complete");
        let summary = operations
            .project()
            .journal()
            .namespace_summaries_page(None, None, 1)
            .unwrap()
            .continue_value()
            .expect("namespace summary must complete")
            .items
            .pop()
            .expect("the produced namespace has a summary");
        assert_eq!(summary.namespace, produced.namespace);
        assert!(
            summary.memory > PASS_MEMORY_BYTES,
            "the fixture must exceed the page limit"
        );
        operations.end_session().unwrap();
        produced.namespace
    };
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(PASS_MEMORY_BYTES)
        .build();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
    );
    let page = operations
        .namespace_claims_page(namespace, None, None, 1)
        .unwrap()
        .continue_value()
        .expect("claims page must complete");
    let mut projected = false;
    let refused =
        operations.namespace_claims_page_with(namespace, None, None, 1, |_page, budget| {
            budget
                .charge_payload(usize::try_from(PASS_MEMORY_BYTES).unwrap())
                .map_err(precision_operations::NativeProducerError::from)?;
            projected = true;
            Ok(std::ops::ControlFlow::Continue(()))
        });
    assert!(
        refused.is_err(),
        "source and projection share one memory bound"
    );
    assert!(!projected, "projection is refused before allocation");
    assert_eq!(
        page.items.len(),
        1,
        "one claim page is admitted under the same pass memory"
    );
}
