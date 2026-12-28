//! The paged analysis listings cover the rows the status reports, and a page under a moved revision is refused.

use super::super::support::{counting_parts, open};
use crate::support::{Workspace, human};
use precision_resource_bounds::ResourceBounds;
use std::sync::{Arc, atomic::AtomicUsize};

#[test]
fn observed_payload_pages_name_the_missing_namespace_when_the_route_is_absent() {
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use precision_journal::{DerivedError, EvidenceKind, JournalError};
    use precision_operations::OperationError;

    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let missing = NamespaceId::new(InputIdentity::of_content(b"unpublished namespace"));
    let claim_error = operations
        .namespace_claims_page(missing, None, None, 1)
        .unwrap_err();
    let evidence_error = operations
        .namespace_rows_page(missing, EvidenceKind::Read, None, None, 1)
        .unwrap_err();
    for error in [claim_error, evidence_error] {
        assert!(
            matches!(
                &error,
                OperationError::Journal(cause)
                    if matches!(cause.as_ref(), JournalError::Derived(DerivedError::MissingNamespace { namespace })
                        if *namespace == missing)
            ),
            "{error:?}"
        );
    }
}

#[test]
fn metadata_page_visits_the_produced_namespace_in_both_roles() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("metadata-native.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &human("native-test", "alice"))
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
    for source in [
        precision_journal::NamespaceSource::Observed,
        precision_journal::NamespaceSource::Confirmed,
    ] {
        let request = precision_journal::NamespaceMetadataPageRequest::builder()
            .source(source)
            .limit(16)
            .build();
        let found = operations
            .namespace_metadata_page_with(&request, |page, _budget, checkpoint| {
                let mut found = false;
                let visited = page.visit(checkpoint, |metadata| {
                    if metadata.namespace() == produced.namespace {
                        found = metadata.available();
                    }
                    Ok::<_, precision_operations::OperationError>(std::ops::ControlFlow::Continue(
                        std::ops::ControlFlow::<()>::Continue(()),
                    ))
                })?;
                let std::ops::ControlFlow::Continue(visited) = visited else {
                    return Ok(std::ops::ControlFlow::Break(()));
                };
                let visited = visited?;
                assert!(visited.is_continue());
                Ok::<_, precision_operations::OperationError>(std::ops::ControlFlow::Continue(
                    found,
                ))
            })
            .unwrap();
        let std::ops::ControlFlow::Continue(found) = found else {
            panic!("metadata projection stopped")
        };
        let found = found.unwrap();
        assert!(found);
    }
}

#[test]
fn claim_pages_of_a_produced_namespace_equal_one_full_page_and_its_summary_row() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("listed-native.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &human("native-test", "alice"))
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
    let summaries = operations
        .namespace_summary_page(None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("summary page must complete");
    let row = summaries
        .items
        .iter()
        .find(|summary| summary.namespace == produced.namespace)
        .expect("the produced namespace is listed");
    assert!(
        row.claim_rows > 0,
        "the fixture must produce claims, or the comparison is vacuous"
    );
    let full = operations
        .namespace_claims_page(produced.namespace, None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("claims page must complete");
    assert_eq!(full.items.len() as u64, row.claim_rows);
    let mut paged = Vec::new();
    let mut after = None;
    loop {
        let page = operations
            .namespace_claims_page(produced.namespace, Some(full.binding), after, 1)
            .unwrap()
            .continue_value()
            .expect("claims page must complete");
        let Some(last) = page.items.last() else {
            break;
        };
        after = Some(last.id());
        paged.extend(page.items);
    }
    assert_eq!(paged, full.items);
}

#[test]
fn a_claims_page_binding_survives_the_publication_of_an_unrelated_namespace() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("unrelated-native.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete")
        .image()
        .identity();
    let first = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    let issued = operations
        .namespace_claims_page(first.namespace, None, None, 1)
        .unwrap()
        .continue_value()
        .expect("claims page must complete");

    let second = operations
        .produce_native(input, &[], 8)
        .unwrap()
        .continue_value()
        .expect("native production must complete");

    assert_ne!(first.namespace, second.namespace);
    let continued = operations
        .namespace_claims_page(first.namespace, Some(issued.binding), None, 1)
        .unwrap()
        .continue_value()
        .expect("claims page must complete");
    assert_eq!(
        continued.binding, issued.binding,
        "the family, content and incarnation of the first namespace did not change"
    );
}

#[test]
fn a_summary_page_under_a_revision_the_selection_left_is_refused() {
    let workspace = Workspace::new();
    let who = human("native-test", "alice");
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let path = workspace.root().join("paged-native.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading must complete")
        .image()
        .identity();
    operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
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
    let error = operations
        .namespace_summary_page(Some(before), None, 10)
        .unwrap_err();
    let mut chain = String::new();
    let mut current: Option<&dyn std::error::Error> = Some(&error);
    while let Some(link) = current {
        chain.push_str(&link.to_string());
        current = link.source();
    }
    assert!(
        chain.contains("page cursor"),
        "a page under the revision the selection moved past must be refused by the journal: {chain}"
    );
}

#[test]
fn the_summary_counts_the_selected_analyses_and_no_invocation() {
    let workspace = Workspace::new();
    let operations = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let summary = operations
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("analysis summary must complete");
    assert_eq!(summary.selected, 0);
    assert_eq!(summary.namespace_count, 0);
    assert_eq!(operations.invocation_count(), 0);
    assert!(
        operations
            .invocations_page(None, None, 10)
            .unwrap()
            .continue_value()
            .expect("invocation page must complete")
            .items
            .is_empty()
    );
}
