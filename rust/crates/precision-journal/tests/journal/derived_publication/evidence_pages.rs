//! Each kind of a namespace's evidence rows pages through exactly the rows its summary counts.

use precision_journal::EvidenceKind;

use super::support::{call_then_memory_code, publish_unselected};
use crate::common::Project;

#[test]
fn evidence_pages_of_each_kind_cover_the_rows_the_summary_counts() {
    let project = Project::new();
    let journal = &project.journal;
    let (namespace, _) = publish_unselected(journal, &call_then_memory_code());
    let summary = journal
        .namespace_summaries_page(None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .into_iter()
        .find(|row| row.namespace == namespace)
        .expect("the published namespace is listed");
    assert!(
        summary.read_rows > 0 && summary.reference_rows > 0,
        "the fixture must publish reads and references, or the comparison is vacuous"
    );
    let kinds = [
        (EvidenceKind::Read, summary.read_rows),
        (EvidenceKind::Reference, summary.reference_rows),
        (EvidenceKind::ReturnRead, summary.return_read_rows),
        (EvidenceKind::ReturnQuery, summary.return_query_rows),
        (EvidenceKind::Refusal, summary.refusal_rows),
    ];
    for (kind, expected) in kinds {
        let mut count = 0_u64;
        let mut after = None;
        let mut binding = None;
        loop {
            let page = journal
                .namespace_rows_page(namespace, kind, binding, after, 1)
                .unwrap()
                .continue_value()
                .expect("evidence page completed");
            binding = Some(page.binding);
            let Some((index, _)) = page.items.last() else {
                break;
            };
            after = Some(*index);
            count += u64::try_from(page.items.len()).unwrap();
        }
        assert_eq!(
            count, expected,
            "every {kind:?} row appears on exactly one page"
        );
    }
}
