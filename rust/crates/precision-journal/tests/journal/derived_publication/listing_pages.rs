//! Paged catalogue listings: each page covers its rows once, in key order, and a page under a moved binding is refused.

use std::collections::BTreeSet;

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_journal::{DerivedError, JournalError};

use super::support::{call_then_memory_code, publish_unselected};
use crate::common::Project;

#[test]
fn namespace_pages_cover_every_namespace_once_in_key_order() {
    let project = Project::new();
    let journal = &project.journal;
    let published: BTreeSet<NamespaceId> = [
        call_then_memory_code(),
        vec![0x90, 0xc3],
        vec![0x90, 0x90, 0xc3],
    ]
    .iter()
    .map(|code| publish_unselected(journal, code).0)
    .collect();
    assert_eq!(
        published.len(),
        3,
        "the fixtures must publish three namespaces, or the comparison is vacuous"
    );
    let summary = journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary completed");
    assert_eq!(summary.namespace_count, 3);
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let page = journal
            .namespace_summaries_page(Some(summary.revision), after, 1)
            .unwrap()
            .continue_value()
            .expect("listing completed");
        let Some(last) = page.items.last() else {
            break;
        };
        after = Some(last.namespace);
        seen.extend(page.items.iter().map(|item| item.namespace));
    }
    assert_eq!(seen.len(), 3, "every namespace appears on exactly one page");
    assert_eq!(seen.iter().copied().collect::<BTreeSet<_>>(), published);
    assert!(
        seen.windows(2).all(|pair| pair[0] < pair[1]),
        "pages follow the namespace key order"
    );
}

#[test]
fn claim_pages_resume_after_their_cursor_and_equal_one_full_page() {
    let project = Project::new();
    let journal = &project.journal;
    let (namespace, claim_count) = publish_unselected(journal, &call_then_memory_code());
    assert!(
        claim_count >= 2,
        "the fixture must publish at least two claims, or resuming is not exercised"
    );
    let full = journal
        .namespace_claims_page(namespace, None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("listing completed");
    let mut paged = Vec::new();
    let mut after = None;
    loop {
        let page = journal
            .namespace_claims_page(namespace, Some(full.binding), after, 1)
            .unwrap()
            .continue_value()
            .expect("listing completed");
        let Some(last) = page.items.last() else {
            break;
        };
        after = Some(last.id());
        paged.extend(page.items);
    }
    assert_eq!(paged, full.items);
    assert_eq!(full.items.len(), claim_count);
}

#[test]
fn a_summary_page_under_a_revision_the_catalogue_left_is_refused() {
    let project = Project::new();
    let journal = &project.journal;
    let (namespace, _) = publish_unselected(journal, &call_then_memory_code());
    let before = journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary completed")
        .revision;
    let page = journal
        .namespace_summaries_page(Some(before), None, 1)
        .unwrap()
        .continue_value()
        .expect("the current revision has its original namespace");
    assert_eq!(page.binding, before);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].namespace, namespace);
    assert!(page.items[0].producing_resources.is_some());
    publish_unselected(journal, &[0x90, 0xc3]);
    let error = journal
        .namespace_summaries_page(Some(before), None, 10)
        .unwrap_err();
    assert!(
        matches!(error, JournalError::Derived(DerivedError::StaleCursor)),
        "a listing bound to a revision the catalogue left must be refused, not mixed: {error:?}"
    );
}

#[test]
fn a_claim_page_names_a_namespace_the_catalogue_does_not_hold() {
    let project = Project::new();
    let absent = NamespaceId::new(InputIdentity::of_content(b"never published"));
    let error = project
        .journal
        .namespace_claims_page(absent, None, None, 1)
        .unwrap_err();
    assert!(
        matches!(
            error,
            JournalError::Derived(DerivedError::MissingNamespace { namespace }) if namespace == absent
        ),
        "a listing of an absent namespace must name it: {error:?}"
    );
    for kind in [
        precision_journal::EvidenceKind::Read,
        precision_journal::EvidenceKind::Reference,
        precision_journal::EvidenceKind::ReturnRead,
        precision_journal::EvidenceKind::ReturnQuery,
        precision_journal::EvidenceKind::Refusal,
    ] {
        let error = project
            .journal
            .namespace_rows_page(absent, kind, None, None, 1)
            .unwrap_err();
        assert!(
            matches!(error, JournalError::Derived(DerivedError::MissingNamespace { namespace })
            if namespace == absent),
            "absent namespace for {kind:?}: {error:?}"
        );
    }
}

#[test]
fn owners_of_a_claim_page_names_the_namespace_that_holds_it() {
    let project = Project::new();
    let journal = &project.journal;
    let (namespace, _) = publish_unselected(journal, &call_then_memory_code());
    let claim = journal
        .namespace_claims_page(namespace, None, None, 1)
        .unwrap()
        .continue_value()
        .expect("listing completed")
        .items
        .remove(0)
        .id();
    let revision = journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary completed")
        .revision;
    let owners = journal
        .claim_owners_page(claim, Some(revision), None, 10)
        .unwrap()
        .continue_value()
        .expect("listing completed");
    assert_eq!(owners.items, vec![namespace]);
    let none = journal
        .claim_owners_page(claim, None, Some(namespace), 10)
        .unwrap()
        .continue_value()
        .expect("listing completed");
    assert!(
        none.items.is_empty(),
        "the page after the last owner is empty"
    );
}
