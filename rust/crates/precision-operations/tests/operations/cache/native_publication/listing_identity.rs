use std::{
    ops::ControlFlow,
    sync::{Arc, atomic::AtomicUsize},
};

use precision_journal::EvidenceKind;
use precision_project_format::{EmissionMode, encode_identity, encode_scoped};
use precision_resource_bounds::ResourceBounds;
use precision_wire_model::WireValue;

use super::super::support::{counting_parts, open};
use crate::support::{Workspace, human};

fn parity<T: WireValue + serde::Serialize>(value: &T) {
    assert_eq!(
        encode_scoped(value, EmissionMode::Identity).unwrap(),
        encode_identity(value).unwrap()
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn actual_listing_items_preserve_the_complete_serde_identity_bytes() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let who = human("listing-identity", "alice");
    let path = workspace.root().join("listing-identity.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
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
    parity(
        &operations
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("analysis summary must complete"),
    );
    operations
        .namespace_summary_page_with(None, None, 16, |page, _| {
            assert_ne!(page.items.len(), 0);
            for item in &page.items {
                parity(item);
            }
            Ok::<_, precision_operations::OperationError>(ControlFlow::Continue(()))
        })
        .unwrap()
        .continue_value()
        .expect("namespace projection must complete")
        .unwrap();
    let claim = operations
        .namespace_claims_page_with(produced.namespace, None, None, 16, |page, _| {
            assert_ne!(page.items.len(), 0);
            for item in &page.items {
                parity(item);
            }
            Ok::<_, precision_operations::OperationError>(ControlFlow::Continue(page.items[0].id()))
        })
        .unwrap()
        .continue_value()
        .expect("claim projection must complete");
    operations
        .claim_owners_page_with(claim, None, None, 16, |page, _| {
            assert_ne!(page.items.len(), 0);
            for item in &page.items {
                parity(item);
            }
            Ok::<_, precision_operations::OperationError>(ControlFlow::Continue(()))
        })
        .unwrap()
        .continue_value()
        .expect("owner projection must complete")
        .unwrap();
    for kind in [
        EvidenceKind::Read,
        EvidenceKind::Reference,
        EvidenceKind::ReturnRead,
        EvidenceKind::ReturnQuery,
        EvidenceKind::Refusal,
    ] {
        operations
            .namespace_rows_page_with(produced.namespace, kind, None, None, 16, |page, _| {
                for item in &page.items {
                    parity(item);
                }
                Ok::<_, precision_operations::OperationError>(ControlFlow::Continue(()))
            })
            .unwrap()
            .continue_value()
            .expect("evidence projection must complete");
    }
    let before = operations
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("analysis summary must complete")
        .revision;
    operations
        .select_native_analysis(input, &[], 4, before, &who)
        .unwrap()
        .continue_value()
        .expect("native selection must complete");
    operations
        .selections_page_with(None, 16, None, |items, _, _| {
            assert_eq!(items.len(), 1);
            for item in &items {
                parity(item);
            }
            Ok::<_, precision_operations::OperationError>(ControlFlow::Continue(()))
        })
        .unwrap()
        .continue_value()
        .expect("selection projection must complete")
        .unwrap();
}
