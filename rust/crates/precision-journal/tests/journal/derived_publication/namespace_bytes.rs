//! The summary reports the bytes of each namespace from its header, and an identical publication keeps them.

use precision_journal::PublicationOutcome;

use super::support::{call_then_memory_code, publish_fixture_outcome, publish_unselected};
use crate::common::Project;
use crate::common::native_publication::native_fixture;

#[test]
fn the_summary_reports_the_bytes_of_a_namespace_and_a_repeat_keeps_them() {
    let project = Project::new();
    let journal = &project.journal;
    let code = call_then_memory_code();
    let (namespace, _) = publish_unselected(journal, &code);
    let page = journal
        .namespace_summaries_page(None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("summary page completed");
    let revision = page.binding;
    let first = page
        .items
        .into_iter()
        .find(|row| row.namespace == namespace)
        .expect("the published namespace is listed");
    assert!(
        first.bytes > 0,
        "a published namespace holds rows, so its bytes are not zero"
    );
    let (same, _, outcome) = publish_fixture_outcome(journal, native_fixture(&code));
    assert_eq!(same, namespace);
    assert_eq!(outcome, PublicationOutcome::Unchanged { revision });
    let repeated = journal
        .namespace_summaries_page(None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .into_iter()
        .find(|row| row.namespace == namespace)
        .expect("the namespace is still listed");
    assert_eq!(
        repeated.bytes, first.bytes,
        "an identical publication stores the same rows, so the same bytes"
    );
}
