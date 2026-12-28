use super::*;
use precision_binary_model::InputIdentity;
use precision_journal::{AppendOutcome, JournalError};

type RawRows = BTreeMap<String, Vec<KeyValue>>;

fn baseline() -> (Project, NamespaceId, NamespaceSummary) {
    let project = Project::new();
    let (namespace, first) = publish(&project.journal, "lifecycle-initial", 0x20);
    assert!(matches!(first, PublicationOutcome::Stored { .. }));
    project
        .journal
        .append(&select_request(
            &summary(&project.journal, namespace).recipe,
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let (same, refreshed) = publish(&project.journal, "lifecycle-baseline", 0x20);
    assert_eq!(same, namespace);
    assert!(matches!(refreshed, PublicationOutcome::Stored { .. }));
    let confirmed = summary(&project.journal, namespace);
    assert_eq!(confirmed.state, NamespaceState::Current);
    (project, namespace, confirmed)
}

fn source_key(rows: &RawRows, namespace: NamespaceId, digest: InputIdentity) -> Vec<u8> {
    let matches: Vec<_> = rows.iter()
        .filter(|(table, _)| table.starts_with("derived-namespaces-"))
        .flat_map(|(_, rows)| rows)
        .filter(|row| row.key().len() == IMMUTABLE_SOURCE_KEY_BYTES
            && row.key().starts_with(namespace.identity().digest())
            && serde_json::from_slice::<serde_json::Value>(row.value()).unwrap()["content_digest"] == digest.to_string())
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "exactly one complete source for the inspected digest"
    );
    matches[0].key().to_vec()
}

fn belongs(table: &str, key: &[u8], source: &[u8]) -> bool {
    if table.starts_with("derived-namespaces-") || table.starts_with("derived-attestations-") {
        key == source
    } else if table.starts_with("derived-items-") {
        key.starts_with(source)
    } else if table.starts_with("derived-owners-") {
        key.ends_with(source)
    } else if table.starts_with("derived-elements-") {
        let suffix = IMMUTABLE_SOURCE_KEY_BYTES + LOGICAL_NAMESPACE_KEY_BYTES;
        key.len() >= suffix
            && &key[key.len() - suffix..key.len() - LOGICAL_NAMESPACE_KEY_BYTES] == source
    } else {
        false
    }
}

fn source_rows(rows: &RawRows, source: &[u8]) -> RawRows {
    rows.iter()
        .filter_map(|(table, rows)| {
            let kept: Vec<_> = rows
                .iter()
                .filter(|row| belongs(table, row.key(), source))
                .cloned()
                .collect();
            (!kept.is_empty()).then(|| (table.clone(), kept))
        })
        .collect()
}

fn assert_released(released: &RawRows, actual: &RawRows) {
    assert!(!released.is_empty());
    for (table, rows) in released {
        for row in rows {
            assert!(
                !actual.get(table).is_some_and(|actual| actual
                    .iter()
                    .any(|candidate| candidate.key() == row.key())),
                "superseded source key remains in {table}: {:02x?}",
                row.key()
            );
        }
    }
}

fn assert_only_sources(rows: &RawRows, sources: &[&[u8]]) {
    let mut productions = 0;
    let mut controls = 0;
    for (table, rows) in rows {
        if !["namespaces", "items", "owners", "elements", "attestations"]
            .iter()
            .any(|role| table.starts_with(&format!("derived-{role}-")))
        {
            continue;
        }
        for row in rows {
            if table.starts_with("derived-namespaces-")
                && row.key().len() == LOGICAL_NAMESPACE_KEY_BYTES
            {
                controls += 1;
                continue;
            }
            assert!(
                sources
                    .iter()
                    .any(|source| belongs(table, row.key(), source)),
                "unexpected historical or orphan source in {table}: {:02x?}",
                row.key()
            );
            if table.starts_with("derived-namespaces-") {
                productions += 1;
            }
        }
    }
    assert_eq!(controls, 1);
    assert_eq!(productions, sources.len());
}

fn assert_drift(
    journal: &Journal<RedbStore>,
    namespace: NamespaceId,
    baseline: InputIdentity,
) -> NamespaceSummary {
    let held = summary(journal, namespace);
    assert_eq!(held.confirmed_content_digest, Some(baseline));
    assert!(matches!(held.state, NamespaceState::Pending {
        cause: PendingCause::Drift { confirmed, observed }
    } if confirmed == baseline && observed == held.content_digest));
    held
}

#[test]
fn refresh_and_repeated_candidates_keep_exact_a_and_only_the_latest_observed_source_until_a_returns()
 {
    use super::usage::{payload_bytes, row_bytes};

    let (project, namespace, confirmed) = baseline();
    let (project, original) = project.read_closed(all_table_rows);
    let a = source_key(&original, namespace, confirmed.content_digest);
    let exact_a = source_rows(&original, &a);
    let examined = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .revision();
    let (_, first_b) = publish(&project.journal, "lifecycle-baseline", 0x21);
    assert!(matches!(first_b, PublicationOutcome::Excluded { .. }));
    let b = assert_drift(&project.journal, namespace, confirmed.content_digest);
    assert_eq!(b.read_revision, Some(examined));
    assert_observed_and_confirmed_reads(&project, namespace);
    let (project, rows) = project.reopened().read_closed(all_table_rows);
    let b_key = source_key(&rows, namespace, b.content_digest);
    let old_b = source_rows(&rows, &b_key);
    assert_retained(&exact_a, &rows);
    assert_only_sources(&rows, &[&a, &b_key]);

    let (_, refresh) = publish(&project.journal, "lifecycle-refreshed-b", 0x21);
    assert!(matches!(refresh, PublicationOutcome::Excluded { .. }));
    let refreshed = assert_drift(&project.journal, namespace, confirmed.content_digest);
    assert_eq!(refreshed.content_digest, b.content_digest);
    assert_eq!(refreshed.read_revision, b.read_revision);
    assert_ne!(refreshed.recipe, b.recipe);
    let (mut project, rows) = project.reopened().read_closed(all_table_rows);
    let refreshed_key = source_key(&rows, namespace, refreshed.content_digest);
    assert_ne!(refreshed_key, b_key);
    assert_retained(&exact_a, &rows);
    assert_released(&old_b, &rows);
    assert_only_sources(&rows, &[&a, &refreshed_key]);
    let mut previous = source_rows(&rows, &refreshed_key);
    let mut raw_before = row_bytes(&rows);
    let mut usage_before = project
        .journal
        .catalog_usage()
        .unwrap()
        .continue_value()
        .expect("catalogue usage completed")
        .actual_bytes();
    for offset in [0x22, 0x23, 0x24] {
        let (_, outcome) = publish(&project.journal, "lifecycle-refreshed-b", offset);
        assert!(matches!(outcome, PublicationOutcome::Excluded { .. }));
        let candidate = assert_drift(&project.journal, namespace, confirmed.content_digest);
        let (reopened, rows) = project.reopened().read_closed(all_table_rows);
        project = reopened;
        let candidate_key = source_key(&rows, namespace, candidate.content_digest);
        assert_retained(&exact_a, &rows);
        assert_released(&previous, &rows);
        assert_only_sources(&rows, &[&a, &candidate_key]);
        let usage = project
            .journal
            .catalog_usage()
            .unwrap()
            .continue_value()
            .expect("catalogue usage completed");
        assert_eq!((usage.namespaces, usage.physical_headers), (1, 2));
        assert_eq!(usage.namespace_bytes, payload_bytes(&rows));
        let attestations = rows
            .iter()
            .filter(|(table, _)| table.starts_with("derived-attestations-"))
            .flat_map(|(_, rows)| rows)
            .map(|row| (row.key().len() + row.value().len()) as u64)
            .sum::<u64>();
        assert_eq!(usage.attestation_bytes, attestations);
        let raw_after = row_bytes(&rows);
        assert_eq!(usage.actual_bytes() + raw_before, usage_before + raw_after);
        raw_before = raw_after;
        usage_before = usage.actual_bytes();
        previous = source_rows(&rows, &candidate_key);
    }
    let (_, returned) = publish(&project.journal, "lifecycle-refreshed-b", 0x20);
    assert!(matches!(returned, PublicationOutcome::Stored { .. }));
    let current = summary(&project.journal, namespace);
    assert_eq!(current.state, NamespaceState::Current);
    assert_eq!(current.content_digest, confirmed.content_digest);
    assert_eq!(
        current.confirmed_content_digest,
        Some(current.content_digest)
    );
    let (_, rows) = project.reopened().read_closed(all_table_rows);
    let current_key = source_key(&rows, namespace, current.content_digest);
    assert_released(&previous, &rows);
    assert_only_sources(&rows, &[&current_key]);
}

fn assert_observed_and_confirmed_reads(project: &Project, namespace: NamespaceId) {
    let reads = |source| {
        let request = precision_journal::PayloadPageRequest::builder()
            .namespace(namespace)
            .source(source)
            .limit(16)
            .build();
        project
            .journal
            .namespace_rows_page_from(&request, precision_journal::EvidenceKind::Read)
            .unwrap()
            .continue_value()
            .expect("listing completed")
            .unwrap()
            .items
    };
    let confirmed_reads = reads(precision_journal::NamespaceSource::Confirmed);
    assert_ne!(
        confirmed_reads,
        [] as [(usize, precision_journal::NamespaceEvidence); 0]
    );
    assert_eq!(
        reads(precision_journal::NamespaceSource::Observed),
        confirmed_reads,
        "same certificate does not require equal accepted execution revision after K3"
    );
}

#[test]
fn stale_b_confirmation_cannot_promote_c_and_a_fresh_human_confirmation_keeps_exact_c() {
    let (project, namespace, confirmed) = baseline();
    let (_, outcome) = publish(&project.journal, "lifecycle-baseline", 0x21);
    assert!(matches!(outcome, PublicationOutcome::Excluded { .. }));
    let examined_b = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .revision();
    let stale = AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .expected_analysis_revision(examined_b)
        .drift_confirmations(vec![namespace])
        .build();
    let (_, outcome) = publish(&project.journal, "lifecycle-baseline", 0x22);
    assert!(matches!(outcome, PublicationOutcome::Excluded { .. }));
    let candidate = assert_drift(&project.journal, namespace, confirmed.content_digest);
    let actual = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .revision();
    let (project, before) = project.read_closed(all_table_rows);
    let refused = project.journal.append(&stale).unwrap_err();
    let JournalError::AnalysisViewChanged(conflict) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(conflict.expected, examined_b);
    assert_eq!(conflict.actual, actual);
    let (project, after) = project.read_closed(all_table_rows);
    assert_eq!(
        after, before,
        "stale confirmation changes no table, control, source, index or attestation"
    );
    let a = source_key(&before, namespace, confirmed.content_digest);
    let old_a = source_rows(&before, &a);
    let c = source_key(&before, namespace, candidate.content_digest);
    let exact_c = source_rows(&before, &c);
    let request = AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .expected_analysis_revision(actual)
        .drift_confirmations(vec![namespace])
        .build();
    assert!(matches!(
        project
            .journal
            .append(&request)
            .unwrap()
            .continue_value()
            .expect("append completed"),
        AppendOutcome::Committed { .. }
    ));
    let promoted = summary(&project.journal, namespace);
    assert_eq!(promoted.state, NamespaceState::Current);
    assert_eq!(promoted.content_digest, candidate.content_digest);
    assert_eq!(
        promoted.confirmed_content_digest,
        Some(candidate.content_digest)
    );
    assert_eq!(
        project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed")
            .namespace_state(namespace),
        Some(&NamespaceState::Current)
    );
    let (project, after) = project.reopened().read_closed(all_table_rows);
    assert_retained(&exact_c, &after);
    assert_released(&old_a, &after);
    assert_only_sources(&after, &[&c]);
    assert_confirmation_unchanged(&project, namespace);
    let (_, repeated) = project.read_closed(all_table_rows);
    assert_eq!(
        repeated, after,
        "repeating a completed confirmation creates no source or journal entry"
    );
}

fn assert_confirmation_unchanged(project: &Project, namespace: NamespaceId) {
    let repeat = AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .expected_analysis_revision(
            project
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed")
                .revision(),
        )
        .drift_confirmations(vec![namespace])
        .build();
    assert!(matches!(
        project
            .journal
            .append(&repeat)
            .unwrap()
            .continue_value()
            .expect("append completed"),
        AppendOutcome::Unchanged
    ));
}
