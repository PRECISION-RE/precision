use super::*;

const MUTABLE_HEADER_TAG: u8 = 2;

fn mutable_format_store(poison_productions: bool) -> tempfile::TempDir {
    let (directory, _) = retired_tag_store(false);
    put(&directory, STATE, CONTROL, &[MUTABLE_HEADER_TAG, 1]);
    if poison_productions {
        let productions = rows(&store(&directory), "derived-namespaces-g1");
        let mut poisoned = 0;
        for (key, _) in productions.into_iter().filter(|(key, _)| key.len() == 64) {
            put(
                &directory,
                "derived-namespaces-g1",
                &key,
                b"not a production",
            );
            poisoned += 1;
        }
        assert!(
            poisoned > 0,
            "the payload-before-tag witness must be present"
        );
    }
    directory
}

fn assert_mutable_format_refused(error: &JournalError) {
    assert!(
        matches!(
            error,
            JournalError::LayoutControlRefused {
                source: precision_journal::LayoutControlError::UnknownTag {
                    tag: MUTABLE_HEADER_TAG
                }
            }
        ),
        "{error:?}"
    );
    assert_eq!(error.store_layout_refusal_kind(), Some("layout-control"));
}

#[test]
fn the_retired_mutable_format_is_refused_before_payload_by_open_and_check_without_writes() {
    for poisoned in [false, true] {
        let directory = mutable_format_store(poisoned);
        let before = every_row(&directory);
        let checked = Journal::<RedbStore>::check_store_layout(&store(&directory)).unwrap_err();
        assert_mutable_format_refused(&checked);
        assert_eq!(every_row(&directory), before);
        let opened = open(&directory).unwrap_err();
        assert_mutable_format_refused(&opened);
        assert_eq!(every_row(&directory), before);
    }
}

#[test]
fn an_llm_cannot_lift_the_retired_mutable_format_or_change_any_table() {
    let directory = mutable_format_store(true);
    let before = every_row(&directory);
    let error = Journal::lift_store_layout(
        &store(&directory),
        &ResourceBounds::default(),
        &llm(),
        TrackingLevel::Complete,
    )
    .unwrap_err();
    assert!(matches!(error, JournalError::StoreLayoutLiftRequiresHuman));
    assert_eq!(every_row(&directory), before);
}

#[test]
fn a_human_lift_of_the_mutable_format_loses_one_baseline_and_invalidates_its_old_page_binding() {
    let project = Project::new();
    let (namespace, _) = publish_unselected(&project.journal, &call_then_memory_code());
    let issued = project
        .journal
        .namespace_claims_page(namespace, None, None, 1)
        .unwrap()
        .continue_value()
        .expect("page completed");
    let incarnation = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary completed")
        .revision
        .incarnation;
    let Project { directory, journal } = project;
    drop(journal);
    put(&directory, STATE, CONTROL, &[MUTABLE_HEADER_TAG, 1]);
    let before = every_row(&directory);
    let metadata = rows(&store(&directory), "derived-namespaces-g1");
    assert_eq!(
        metadata.iter().filter(|(key, _)| key.len() == 32).count(),
        1
    );
    assert_eq!(
        metadata.iter().filter(|(key, _)| key.len() == 64).count(),
        1
    );

    let lifted = lift(&directory).unwrap();
    assert_eq!(lifted.baselines.attributed_headers, 2);
    assert_eq!(lifted.baselines.namespaces, 1);
    assert_eq!(lifted.baselines.unattributable_headers, 0);
    let after = every_row(&directory);
    for table in ["journal", "entities", "manifest", "checkpoints"] {
        assert_eq!(
            after.get(table),
            before.get(table),
            "canonical table {table}"
        );
    }
    let reopened = open(&directory).unwrap();
    assert_eq!(reopened.schema_admission(), &StoreSchemaAdmission::Current);
    assert_ne!(
        reopened
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary completed")
            .revision
            .incarnation,
        incarnation
    );
    drop(reopened);
    assert_eq!(
        rows(&store(&directory), STATE)
            .into_iter()
            .find(|(key, _)| key == CONTROL)
            .map(|(_, value)| value),
        Some(vec![3, 1])
    );
    let project = Project {
        journal: open(&directory).unwrap(),
        directory,
    };
    let (again, _) = publish_without_baseline(&project.journal, &call_then_memory_code());
    assert_eq!(again, namespace);
    let summary = status_evidence(&project.journal)
        .namespaces
        .remove(&namespace)
        .unwrap();
    assert!(matches!(
        summary.state,
        NamespaceState::Pending {
            cause: PendingCause::BaselineUnavailable { .. }
        }
    ));
    let error = project
        .journal
        .namespace_claims_page(namespace, Some(issued.binding), None, 1)
        .unwrap_err();
    assert!(
        matches!(
            error,
            JournalError::Derived(precision_journal::DerivedError::StaleCursor)
        ),
        "{error:?}"
    );
}

pub(super) fn assert_source_rows_present(
    tables: &std::collections::BTreeMap<String, Vec<precision_store::KeyValue>>,
) {
    for (role, minimum_key_bytes) in [
        ("namespaces", 32),
        ("items", 73),
        ("owners", 96),
        ("elements", 96),
        ("attestations", 64),
    ] {
        let prefix = format!("derived-{role}-g");
        let rows: Vec<_> = tables
            .iter()
            .filter(|(name, _)| name.starts_with(&prefix))
            .flat_map(|(_, rows)| rows)
            .collect();
        assert!(!rows.is_empty(), "the purge witness has no {role}");
        assert!(
            rows.iter().all(|row| row.key().len() >= minimum_key_bytes),
            "invalid {role} source key"
        );
        if role == "namespaces" {
            assert!(
                rows.iter().any(|row| row.key().len() == 32),
                "no logical control before purge"
            );
            assert!(
                rows.iter().any(|row| row.key().len() == 64),
                "no complete production before purge"
            );
        }
    }
}
