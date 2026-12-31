//! Regenerable payload publication is atomic, bounded and keyed by catalogue incarnation and input witness.
use crate::common::{Project, assert_request, input, manifest_bytes, name_claim, person};
use precision_binary_model::InputIdentity;
use precision_claims::{Producer, ProducerName, ProducerVersion, SourceClass};
use precision_journal::constants::{
    CACHE_RESULTS_TABLE, CACHE_SCAN_PAGE_SIZE, CACHE_STAMPS_TABLE, JOURNAL_TABLE,
};
use precision_journal::{
    CacheConfiguration, CacheError, CacheKey, CacheWriteOutcome, JournalError, Sequence,
};
use precision_project_format::encode_record;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

/// Stamp row layout as the cache writes it: the same fields in the same order.
#[derive(serde::Serialize)]
struct StampRecord {
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<InputIdentity>,
    incarnation: InputIdentity,
    witness: InputIdentity,
    written: Sequence,
}

fn witness() -> InputIdentity {
    InputIdentity::of_content(b"no-return-witness")
}

fn key(project: &Project, configuration: &[u8]) -> CacheKey {
    key_under(project, configuration, witness())
}

fn key_under(project: &Project, configuration: &[u8], witness: InputIdentity) -> CacheKey {
    project
        .journal
        .cache_key(
            input(),
            &Producer::builder()
                .name(ProducerName::new("derived-analysis").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
            CacheConfiguration::of(configuration),
            witness,
        )
        .unwrap()
        .continue_value()
        .expect("cache key projection must complete")
}

fn edit_store(project: Project, edit: impl FnOnce(&mut <RedbStore as Store>::Writer)) -> Project {
    let bounds = *project.journal.bounds();
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let mut writer = store.write().unwrap();
    edit(&mut writer);
    writer.commit().unwrap();
    let journal = crate::common::open_journal(store, directory.path(), bounds)
        .unwrap()
        .continue_value()
        .expect("journal open must complete");
    Project { directory, journal }
}

#[test]
fn snapshot_keys_keep_the_witness_and_incarnation_of_the_snapshot_they_read() {
    let project = Project::new();
    let identity = key(&project, b"snapshot").identity().clone();
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let old = snapshot.cache_key(identity.clone(), witness());
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "later",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append must complete");
    assert_eq!(
        project.journal.cache_result(&old, b"old").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    let current = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .cache_key(identity, witness());
    assert_eq!(current, old);
    assert_eq!(
        project.journal.cached_result(&current).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"old".to_vec()))
    );
}

#[test]
fn a_malformed_journal_key_refuses_publication_and_writes_no_row() {
    let project = Project::new();
    let original = key(&project, b"corrupt");
    let project = edit_store(project, |writer| {
        writer.put(JOURNAL_TABLE, &[255], b"invalid entry").unwrap();
    });
    for error in [
        project.journal.last_sequence().unwrap_err(),
        project.journal.arbitration_snapshot().unwrap_err(),
        project
            .journal
            .cache_result(&original, b"invalid")
            .unwrap_err(),
    ] {
        assert!(matches!(error, JournalError::SequenceKeyEncoding { key } if key == [255]));
    }
    edit_store(project, |writer| {
        assert_eq!(writer.last(CACHE_STAMPS_TABLE).unwrap(), None);
        assert_eq!(writer.last(CACHE_RESULTS_TABLE).unwrap(), None);
    });
}

/// A stamp no build of this cache writes.
const DAMAGED_STAMP: &[u8] = &[7];

fn publish(project: &Project, key: &CacheKey, payload: &[u8]) {
    assert_eq!(
        project.journal.cache_result(key, payload).unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
}

fn payload_of(project: &Project, key: &CacheKey) -> Option<Vec<u8>> {
    project
        .journal
        .cached_result(key)
        .unwrap()
        .continue_value()
        .expect("cache read must complete")
}

fn row_name(key: &CacheKey) -> Vec<u8> {
    encode_record(key.identity()).unwrap()
}

/// Writes `bytes` in the row of `key`, in one of the two cache tables.
fn overwrite(
    project: Project,
    table: precision_store::TableName<'static>,
    key: &CacheKey,
    bytes: &[u8],
) -> Project {
    let namespace = row_name(key);
    edit_store(project, |writer| {
        writer.put(table, &namespace, bytes).unwrap();
    })
}

/// The identities under which the report of `key` is refused.
fn refused(project: &Project, key: &CacheKey) -> (InputIdentity, InputIdentity) {
    match project.journal.cached_result(key).unwrap_err() {
        JournalError::Cache(
            CacheError::DamagedStamp {
                publication,
                content,
                ..
            }
            | CacheError::ContentMismatch {
                publication,
                content,
            },
        ) => (publication, content),
        other => panic!("expected a refused report, got {other:?}"),
    }
}

fn discard(project: &Project, (publication, content): (InputIdentity, InputIdentity)) -> bool {
    project
        .journal
        .discard_cached_result(publication, content)
        .unwrap()
        .continue_value()
        .expect("discard must complete")
}

#[test]
fn a_damaged_stamp_refuses_its_own_report_and_blocks_no_other() {
    let project = Project::new();
    let damaged = key(&project, b"damaged");
    let neighbor = key(&project, b"neighbor");
    publish(&project, &damaged, b"kept");
    publish(&project, &neighbor, b"first");
    let project = overwrite(project, CACHE_STAMPS_TABLE, &damaged, DAMAGED_STAMP);

    let named = refused(&project, &damaged);
    assert_eq!(named.1, InputIdentity::of_content(b"kept"));
    assert!(matches!(
        project.journal.cached_result(&damaged).unwrap_err(),
        JournalError::Cache(CacheError::DamagedStamp { .. })
    ));
    publish(&project, &neighbor, b"replacement");
    assert_eq!(
        payload_of(&project, &neighbor),
        Some(b"replacement".to_vec())
    );
    // Publishing beside the damaged row leaves it named as it was.
    assert_eq!(refused(&project, &damaged), named);

    assert!(discard(&project, named));
    assert!(!discard(&project, named));
    assert_eq!(payload_of(&project, &damaged), None);
    assert_eq!(
        payload_of(&project, &neighbor),
        Some(b"replacement".to_vec())
    );
    publish(&project, &damaged, b"again");
    assert_eq!(payload_of(&project, &damaged), Some(b"again".to_vec()));
}

#[test]
fn a_discard_removes_the_row_it_names_whatever_state_the_others_are_in() {
    let mut project = Project::new();
    let mut keys: Vec<_> = [&b"one"[..], b"two", b"three", b"four"]
        .into_iter()
        .map(|configuration| key(&project, configuration))
        .collect();
    // The order of the rows in the store, so that damaged rows stand before and after each named one.
    keys.sort_by_key(row_name);
    for key in &keys {
        publish(&project, key, b"report");
    }
    let [stamp, payload, both, sound] = keys.try_into().unwrap();
    project = overwrite(project, CACHE_STAMPS_TABLE, &stamp, DAMAGED_STAMP);
    project = overwrite(project, CACHE_RESULTS_TABLE, &payload, b"changed");
    project = overwrite(project, CACHE_STAMPS_TABLE, &both, DAMAGED_STAMP);
    project = overwrite(project, CACHE_RESULTS_TABLE, &both, b"changed too");

    let damaged = [&stamp, &payload, &both];
    let named = damaged.map(|key| refused(&project, key));
    // A publication identity with the content of another row names nothing.
    assert!(!discard(&project, (named[0].0, named[2].1)));
    for index in [1, 2, 0] {
        assert!(discard(&project, named[index]), "row {index}");
        assert_eq!(payload_of(&project, damaged[index]), None, "row {index}");
    }
    assert_eq!(payload_of(&project, &sound), Some(b"report".to_vec()));
}

#[test]
fn a_refusal_of_a_damaged_stamp_is_void_once_its_row_changed() {
    let project = Project::new();
    let original = key(&project, b"changing");
    publish(&project, &original, b"first");
    let project = overwrite(project, CACHE_STAMPS_TABLE, &original, DAMAGED_STAMP);
    let named = refused(&project, &original);

    let project = overwrite(project, CACHE_STAMPS_TABLE, &original, &[8]);
    assert!(!discard(&project, named));
    let project = overwrite(project, CACHE_STAMPS_TABLE, &original, DAMAGED_STAMP);
    let project = overwrite(project, CACHE_RESULTS_TABLE, &original, b"other bytes");
    assert!(!discard(&project, named));

    // A new report takes the place of the damaged row of its own key.
    publish(&project, &original, b"replacement");
    assert!(!discard(&project, named));
    assert_eq!(
        payload_of(&project, &original),
        Some(b"replacement".to_vec())
    );
}

#[test]
fn a_stamp_of_an_unknown_form_is_a_damaged_stamp() {
    let project = Project::new();
    let original = key(&project, b"form");
    publish(&project, &original, b"report");
    let project = overwrite(
        project,
        CACHE_STAMPS_TABLE,
        &original,
        br#"{"generation":"1"}"#,
    );

    assert!(matches!(
        project.journal.cached_result(&original).unwrap_err(),
        JournalError::Cache(CacheError::DamagedStamp { .. })
    ));
}

#[test]
fn a_damaged_stamp_without_a_payload_is_a_miss_and_leaves_with_the_next_publication() {
    let project = Project::new();
    let lost = key(&project, b"lost");
    let next = key(&project, b"next");
    let namespace = row_name(&lost);
    let project = overwrite(project, CACHE_STAMPS_TABLE, &lost, DAMAGED_STAMP);

    assert_eq!(payload_of(&project, &lost), None);
    publish(&project, &next, b"report");
    edit_store(project, |writer| {
        assert_eq!(writer.get(CACHE_STAMPS_TABLE, &namespace).unwrap(), None);
    });
}

#[test]
fn a_damaged_row_counts_in_the_bounds_and_is_evicted_before_older_readable_rows() {
    let project = Project::with_bounds(ResourceBounds::builder().derived_cache_count(3).build());
    let [oldest, damaged, newer, newest] =
        [&b"oldest"[..], b"damaged", b"newer", b"newest"].map(|name| key(&project, name));
    publish(&project, &oldest, b"report");
    publish(&project, &damaged, b"report");
    let project = overwrite(project, CACHE_STAMPS_TABLE, &damaged, DAMAGED_STAMP);
    let namespace = row_name(&damaged);

    publish(&project, &newer, b"report");
    assert!(matches!(
        project.journal.cached_result(&damaged).unwrap_err(),
        JournalError::Cache(CacheError::DamagedStamp { .. })
    ));
    publish(&project, &newest, b"report");

    for key in [&oldest, &newer, &newest] {
        assert_eq!(payload_of(&project, key), Some(b"report".to_vec()));
    }
    edit_store(project, |writer| {
        for table in [CACHE_STAMPS_TABLE, CACHE_RESULTS_TABLE] {
            assert_eq!(writer.get(table, &namespace).unwrap(), None);
        }
    });
}

#[test]
fn a_stamp_at_the_last_write_order_blocks_no_publication() {
    let project = Project::new();
    let spent = key(&project, b"spent");
    let neighbor = key(&project, b"neighbor");
    publish(&project, &spent, b"report");
    let stamp = encode_record(&StampRecord {
        content: Some(InputIdentity::of_content(b"report")),
        incarnation: spent.incarnation(),
        witness: spent.witness(),
        written: Sequence::new(u64::MAX),
    })
    .unwrap();
    let project = overwrite(project, CACHE_STAMPS_TABLE, &spent, &stamp);

    publish(&project, &neighbor, b"first");
    publish(&project, &neighbor, b"second");

    assert_eq!(payload_of(&project, &neighbor), Some(b"second".to_vec()));
    assert_eq!(payload_of(&project, &spent), Some(b"report".to_vec()));
}

#[test]
fn changing_one_digit_of_a_canonical_payload_is_refused_until_a_new_publication() {
    let project = Project::new();
    let original = key(&project, b"tampered");
    let namespace = encode_record(original.identity()).unwrap();
    let first = br#"{"count":1}"#;
    let second = br#"{"count":2}"#;
    assert!(matches!(
        project.journal.cache_result(&original, first).unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    ));
    let project = edit_store(project, |writer| {
        writer.put(CACHE_RESULTS_TABLE, &namespace, second).unwrap();
    });
    let refused = project.journal.cached_result(&original).unwrap_err();
    assert!(matches!(
        refused,
        JournalError::Cache(CacheError::ContentMismatch {content, ..})
            if content == InputIdentity::of_content(second)
    ));
    // A real publication of the substituted bytes still has to replace the stamp.
    assert!(matches!(
        project.journal.cache_result(&original, second).unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    ));
    assert_eq!(
        project.journal.cached_result(&original).unwrap(),
        std::ops::ControlFlow::Continue(Some(second.to_vec()))
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
}

#[test]
fn an_unsealed_legacy_row_is_a_miss_until_republished_even_if_its_bytes_are_unchanged() {
    let project = Project::new();
    let original = key(&project, b"unsealed");
    let namespace = encode_record(original.identity()).unwrap();
    let old_stamp = StampRecord {
        content: None,
        incarnation: original.incarnation(),
        witness: original.witness(),
        written: Sequence::new(1),
    };
    let project = edit_store(project, |writer| {
        writer
            .put(CACHE_RESULTS_TABLE, &namespace, b"legacy")
            .unwrap();
        writer
            .put(
                CACHE_STAMPS_TABLE,
                &namespace,
                &encode_record(&old_stamp).unwrap(),
            )
            .unwrap();
    });
    assert_eq!(
        project.journal.cached_result(&original).unwrap(),
        std::ops::ControlFlow::Continue(None)
    );
    assert!(matches!(
        project.journal.cache_result(&original, b"legacy").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    ));
    assert_eq!(
        project.journal.cached_result(&original).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"legacy".to_vec()))
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
}

#[test]
fn discarding_a_refused_publication_checks_the_stamp_and_the_actual_bytes_inside_the_writer() {
    use std::ops::ControlFlow::Continue;

    let project = Project::new();
    let original = key(&project, b"broken");
    let other = key(&project, b"neighbor");
    for key in [&original, &other] {
        assert_eq!(
            project.journal.cache_result(key, b"one").unwrap(),
            Continue(CacheWriteOutcome::Stored)
        );
    }
    let namespace = encode_record(original.identity()).unwrap();
    let damage = |project, bytes: &[u8]| {
        edit_store(project, |writer| {
            writer.put(CACHE_RESULTS_TABLE, &namespace, bytes).unwrap();
        })
    };
    let refused = |project: &Project| {
        let JournalError::Cache(CacheError::ContentMismatch {
            publication,
            content,
        }) = project.journal.cached_result(&original).unwrap_err()
        else {
            panic!("expected failed content verification")
        };
        (publication, content)
    };
    let project = damage(project, b"two");
    let (first, content) = refused(&project);
    let project = damage(project, b"next");
    assert_eq!(
        project
            .journal
            .discard_cached_result(first, content)
            .unwrap(),
        Continue(false)
    );
    assert_eq!(
        refused(&project),
        (first, InputIdentity::of_content(b"next"))
    );
    assert_eq!(
        project.journal.cache_result(&original, b"three").unwrap(),
        Continue(CacheWriteOutcome::Stored)
    );
    let project = damage(project, b"two");
    let (later, found) = refused(&project);
    assert_ne!(first, later);
    assert_eq!(content, found);
    assert_eq!(
        project
            .journal
            .discard_cached_result(first, content)
            .unwrap(),
        Continue(false)
    );
    assert_eq!(
        project.journal.discard_cached_result(later, found).unwrap(),
        Continue(true)
    );
    assert_eq!(
        project.journal.discard_cached_result(later, found).unwrap(),
        Continue(false)
    );
    assert_eq!(
        project.journal.cached_result(&original).unwrap(),
        Continue(None)
    );
    assert_eq!(
        project.journal.cached_result(&other).unwrap(),
        Continue(Some(b"one".to_vec()))
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    edit_store(project, |writer| {
        for table in [CACHE_RESULTS_TABLE, CACHE_STAMPS_TABLE] {
            assert_eq!(writer.get(table, &namespace).unwrap(), None);
        }
    });
}

#[test]
fn missing_payload_or_stamp_is_recomputed_without_canonical_loss() {
    for missing in [CACHE_STAMPS_TABLE, CACHE_RESULTS_TABLE] {
        let project = Project::new();
        let original = key(&project, b"lost");
        assert!(
            project
                .journal
                .cache_result(&original, b"lost")
                .unwrap()
                .is_continue()
        );
        let namespace = encode_record(original.identity()).unwrap();
        let project = edit_store(project, |writer| {
            writer.delete(missing, &namespace).unwrap();
        });
        assert_eq!(
            project.journal.cached_result(&original).unwrap(),
            std::ops::ControlFlow::Continue(None)
        );
        assert_eq!(
            project
                .journal
                .cache_result(&original, b"recomputed")
                .unwrap(),
            std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
        );
        assert_eq!(
            project.journal.cached_result(&original).unwrap(),
            std::ops::ControlFlow::Continue(Some(b"recomputed".to_vec()))
        );
        assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    }
}

#[test]
fn rows_of_another_catalogue_incarnation_are_reclaimed_across_every_bounded_page() {
    let project = Project::with_bounds(ResourceBounds::builder().derived_cache_count(1).build());
    let base = key(&project, b"base");
    let rebuilt = InputIdentity::of_content(b"rebuilt-catalogue");
    let project = edit_store(project, |writer| {
        for index in 0..=CACHE_SCAN_PAGE_SIZE {
            let identity = precision_journal::CacheIdentity::builder()
                .input(input())
                .producer(base.identity().producer().clone())
                .configuration(CacheConfiguration::of(&index.to_be_bytes()))
                .build();
            let namespace = encode_record(&identity).unwrap();
            let stamp = StampRecord {
                content: None,
                incarnation: rebuilt,
                witness: witness(),
                written: Sequence::NONE,
            };
            writer
                .put(CACHE_RESULTS_TABLE, &namespace, b"stale")
                .unwrap();
            writer
                .put(
                    CACHE_STAMPS_TABLE,
                    &namespace,
                    &encode_record(&stamp).unwrap(),
                )
                .unwrap();
        }
    });
    let current = key(&project, b"current");
    assert!(
        project
            .journal
            .cache_result(&current, b"new")
            .unwrap()
            .is_continue()
    );
    let expected = encode_record(current.identity()).unwrap();
    edit_store(project, |writer| {
        for table in [CACHE_STAMPS_TABLE, CACHE_RESULTS_TABLE] {
            let rows = writer
                .scan_from(table, &[], CACHE_SCAN_PAGE_SIZE + 1)
                .unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].key(), expected);
        }
    });
}

#[test]
fn a_changed_policy_keeps_the_report_only_while_its_witness_is_unchanged() {
    use precision_claims::{
        FactKind, KindPolicy, OverrideTarget, Policy, PolicyOverride, SourceActivation,
        SourceActivationOverride, SourceSelector,
    };
    use precision_journal::ManifestEdit;
    let project = Project::new();
    let activation = SourceActivationOverride::builder()
        .selector(
            SourceSelector::builder()
                .source(SourceClass::AnalysisHeuristic)
                .build(),
        )
        .activation(SourceActivation::Disabled)
        .decided_by(person())
        .build();
    let rank = PolicyOverride::builder()
        .target(OverrideTarget::Kind {
            kind: FactKind::Name,
        })
        .policy(
            KindPolicy::builder()
                .combiner(Policy::default().base(FactKind::Name).combiner())
                .ranking(Vec::new())
                .build(),
        )
        .decided_by(person())
        .build();
    for edit in [
        ManifestEdit::override_source_activation(activation),
        ManifestEdit::override_policy(rank),
    ] {
        let previous = key(&project, b"policy");
        project
            .journal
            .cache_result(&previous, b"prior inputs")
            .unwrap()
            .continue_value()
            .expect("cache publication must complete");
        project
            .journal
            .append(&crate::common::manifest_request(person(), vec![edit]))
            .unwrap()
            .continue_value()
            .expect("append must complete");
        assert_eq!(
            project.journal.cached_result(&previous).unwrap(),
            std::ops::ControlFlow::Continue(Some(b"prior inputs".to_vec()))
        );
        let changed = key_under(&project, b"policy", InputIdentity::of_content(b"changed"));
        assert_eq!(
            project.journal.cached_result(&changed).unwrap(),
            std::ops::ControlFlow::Continue(None)
        );
        assert_eq!(
            project.journal.cache_result(&previous, b"late").unwrap(),
            std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
        );
    }
}

#[test]
fn external_claim_edits_keep_the_report_while_its_witness_is_unchanged() {
    use precision_project_format::{EntityFile, TreeReader, replace_file};
    let project = Project::new();
    let original = key(&project, b"external");
    project
        .journal
        .cache_result(&original, b"prior tree")
        .unwrap()
        .continue_value()
        .expect("cache publication must complete");
    let claim = name_claim(0x1000, "external", SourceClass::ForeignImport);
    let outside = EntityFile::builder()
        .element(crate::common::element(0x1000))
        .claims([claim.clone()])
        .build()
        .unwrap();
    replace_file(&project.file_of(0x1000), &outside.to_bytes().unwrap()).unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    project
        .journal
        .import_external(&tree, None, person())
        .unwrap()
        .continue_value()
        .expect("import must complete");
    assert_eq!(
        project.journal.cached_result(&original).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"prior tree".to_vec()))
    );
    assert_eq!(
        project
            .journal
            .import_external(&tree, None, person())
            .unwrap(),
        std::ops::ControlFlow::Continue(precision_journal::AppendOutcome::Unchanged)
    );
    assert_eq!(key(&project, b"external"), original);
    assert_eq!(
        project
            .journal
            .entity(claim.content().element())
            .unwrap()
            .claims(),
        &[claim]
    );
}

#[test]
#[cfg(feature = "fault-injection")]
fn interrupted_cache_publication_keeps_payload_and_stamp_atomic() {
    use crate::common::journal_on_power_cut_disk;
    use precision_store_redb::{PowerCutDisk, SurvivalPolicy};
    let base = PowerCutDisk::new();
    let directory = tempfile::tempdir().unwrap();
    drop(journal_on_power_cut_disk(&base, &directory));
    let image = base.surviving_image(SurvivalPolicy::SyncedOnly);
    let counting = PowerCutDisk::from_image(image.clone());
    let project = Project {
        journal: journal_on_power_cut_disk(&counting, &directory),
        directory,
    };
    let original = key(&project, b"cut");
    let started = counting.operations();
    project
        .journal
        .cache_result(&original, b"whole payload")
        .unwrap()
        .continue_value()
        .expect("cache publication must complete");
    let operations = counting.operations() - started;
    let mut interrupted = 0;
    let mut survived = 0;
    for cut in 0..=operations {
        for policy in [
            SurvivalPolicy::SyncedOnly,
            SurvivalPolicy::Everything,
            SurvivalPolicy::AlternatingUnsynced,
        ] {
            let directory = tempfile::tempdir().unwrap();
            let disk = PowerCutDisk::from_image(image.clone());
            let journal = journal_on_power_cut_disk(&disk, &directory);
            disk.cut_power_at_operation(disk.operations() + cut);
            let outcome = journal.cache_result(&original, b"whole payload");
            assert!(!matches!(&outcome, Ok(std::ops::ControlFlow::Break(()))));
            if disk.lost_power() {
                interrupted += 1;
                assert!(
                    outcome.is_err(),
                    "cut {cut}: interrupted publication must fail"
                );
            }
            drop(journal);
            let recovered = PowerCutDisk::from_image(disk.surviving_image(policy));
            let journal = journal_on_power_cut_disk(&recovered, &directory);
            let memory = precision_resource_bounds::ScopedMemory::new(journal.bounds());
            assert!(
                journal
                    .recover(None, &memory, &|| Ok(()))
                    .unwrap()
                    .is_continue()
            );
            match journal
                .cached_result(&original)
                .unwrap()
                .continue_value()
                .expect("cache read must complete")
            {
                Some(payload) => {
                    survived += 1;
                    assert_eq!(payload, b"whole payload");
                }
                None => assert!(
                    !(matches!(&outcome, Ok(std::ops::ControlFlow::Continue(_)))
                        && policy == SurvivalPolicy::SyncedOnly),
                    "cut {cut}: returned publication must be durable"
                ),
            }
            assert_eq!(journal.last_sequence().unwrap(), Sequence::NONE);
            assert_eq!(journal.entities().unwrap(), []);
            drop(journal);
            let store = RedbStore::open_with_backend(recovered.backend()).unwrap();
            let reader = store.read().unwrap();
            let namespace = encode_record(original.identity()).unwrap();
            assert_eq!(
                reader
                    .get(CACHE_RESULTS_TABLE, &namespace)
                    .unwrap()
                    .is_some(),
                reader
                    .get(CACHE_STAMPS_TABLE, &namespace)
                    .unwrap()
                    .is_some()
            );
        }
    }
    assert!(interrupted > 0);
    assert!(survived > 0);
}

#[test]
fn cache_publication_preserves_canonical_files_journal_events_and_restart() {
    let project = Project::new();
    let before = manifest_bytes(&project);
    let events = project.journal.subscribe();
    let first = key(&project, b"options-a");
    let other = key(&project, b"options-b");
    assert_eq!(
        project.journal.cached_result(&first).unwrap(),
        std::ops::ControlFlow::Continue(None)
    );
    assert_eq!(
        project.journal.cache_result(&first, b"analysis-a").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    assert_eq!(
        project.journal.cache_result(&first, b"analysis-a").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Unchanged)
    );
    assert_eq!(
        project.journal.cached_result(&other).unwrap(),
        std::ops::ControlFlow::Continue(None)
    );
    assert_eq!(
        project.journal.cache_result(&other, b"analysis-b").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    assert_eq!(manifest_bytes(&project), before);
    let project = project.reopened();
    assert_eq!(
        project.journal.cached_result(&first).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"analysis-a".to_vec()))
    );
    assert_eq!(
        project.journal.cached_result(&other).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"analysis-b".to_vec()))
    );
    assert_eq!(
        project
            .journal
            .cache_result(&first, b"recomputed-a")
            .unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    assert_eq!(
        project.journal.cached_result(&first).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"recomputed-a".to_vec()))
    );
}

#[test]
fn append_undo_and_no_op_keep_the_report_while_its_key_is_unchanged() {
    let project = Project::new();
    let claim = name_claim(0x1000, "name", SourceClass::HumanDecision);
    let request = assert_request(std::slice::from_ref(&claim));
    assert!(project.journal.append(&request).unwrap().is_continue());
    let first = key(&project, b"options");
    assert!(
        project
            .journal
            .cache_result(&first, b"before")
            .unwrap()
            .is_continue()
    );
    assert!(project.journal.append(&request).unwrap().is_continue());
    assert_eq!(key(&project, b"options"), first);
    project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap()
        .continue_value()
        .expect("revert must complete");
    assert_eq!(key(&project, b"options"), first);
    assert_eq!(
        project.journal.cached_result(&first).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"before".to_vec()))
    );
    let project = project.reopened();
    assert_eq!(
        project.journal.cached_result(&first).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"before".to_vec()))
    );
}

#[test]
fn a_publication_racing_an_edit_is_stored_under_the_key_it_was_made_with() {
    for address in 0..16 {
        let project = Project::new();
        let original = key(&project, b"options");
        let barrier = std::sync::Barrier::new(2);
        let outcome = std::thread::scope(|threads| {
            let worker = threads.spawn(|| {
                barrier.wait();
                project
                    .journal
                    .cache_result(&original, b"old-analysis")
                    .unwrap()
            });
            barrier.wait();
            project
                .journal
                .append(&assert_request(&[name_claim(
                    address,
                    "changed",
                    SourceClass::HumanDecision,
                )]))
                .unwrap()
                .continue_value()
                .expect("append must complete");
            worker.join().unwrap()
        });
        assert_eq!(
            outcome,
            std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
        );
        assert_eq!(
            project.journal.cached_result(&original).unwrap(),
            std::ops::ControlFlow::Continue(Some(b"old-analysis".to_vec()))
        );
        let changed = key_under(&project, b"options", InputIdentity::of_content(b"changed"));
        assert_eq!(
            project.journal.cached_result(&changed).unwrap(),
            std::ops::ControlFlow::Continue(None)
        );
    }
}

/// Storage bytes of one row written with `payload` under `key`, as the bounds count it.
fn cost(key: &CacheKey, payload: &[u8]) -> u64 {
    let namespace = encode_record(key.identity()).unwrap();
    let stamp = encode_record(&StampRecord {
        content: Some(InputIdentity::of_content(payload)),
        incarnation: key.incarnation(),
        witness: key.witness(),
        written: Sequence::new(1),
    })
    .unwrap();
    (namespace.len() + namespace.len() + stamp.len() + payload.len()) as u64
}

#[test]
fn an_oversize_payload_is_refused_and_the_cumulative_bound_evicts_the_oldest_row() {
    let project = Project::new();
    let first = key(&project, b"a");
    let second = key(&project, b"b");
    let size = cost(&first, b"data");
    let project = project.reopened_with_bounds(
        ResourceBounds::builder()
            .derived_cache_size_bytes(size)
            .build(),
    );
    assert_eq!(
        project.journal.cache_result(&first, b"data").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    assert!(matches!(
        project.journal.cache_result(&first, b"data!").unwrap_err(),
        JournalError::Cache(CacheError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::DerivedCacheSize,
            ..
        }))
    ));
    assert!(matches!(
        project.journal.cache_result(&second, b"data!").unwrap_err(),
        JournalError::Cache(CacheError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::DerivedCacheSize,
            ..
        }))
    ));
    assert_eq!(
        project.journal.cached_result(&first).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"data".to_vec()))
    );
    assert_eq!(
        project.journal.cached_result(&second).unwrap(),
        std::ops::ControlFlow::Continue(None)
    );
    assert_eq!(
        project.journal.cache_result(&second, b"data").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    assert_eq!(
        project.journal.cached_result(&first).unwrap(),
        std::ops::ControlFlow::Continue(None)
    );
    assert_eq!(
        project.journal.cached_result(&second).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"data".to_vec()))
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    let project = project.reopened_with_bounds(
        ResourceBounds::builder()
            .derived_cache_size_bytes(size - 1)
            .build(),
    );
    assert!(matches!(
        project.journal.cached_result(&second).unwrap_err(),
        JournalError::Cache(CacheError::Bound(_))
    ));
}

#[test]
fn the_count_bound_evicts_the_oldest_rows_and_keeps_the_newest() {
    let project = Project::with_bounds(ResourceBounds::builder().derived_cache_count(2).build());
    let first = key(&project, b"a");
    let second = key(&project, b"b");
    let third = key(&project, b"c");
    assert!(
        project
            .journal
            .cache_result(&first, b"one")
            .unwrap()
            .is_continue()
    );
    assert!(
        project
            .journal
            .cache_result(&second, b"two")
            .unwrap()
            .is_continue()
    );
    assert_eq!(
        project.journal.cache_result(&third, b"three").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    assert_eq!(
        project.journal.cached_result(&first).unwrap(),
        std::ops::ControlFlow::Continue(None)
    );
    assert_eq!(
        project.journal.cached_result(&second).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"two".to_vec()))
    );
    assert_eq!(
        project.journal.cached_result(&third).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"three".to_vec()))
    );
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "changed",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append must complete");
    let current = key(&project, b"c");
    assert_eq!(
        project.journal.cache_result(&current, b"new").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    assert_eq!(
        project.journal.cached_result(&current).unwrap(),
        std::ops::ControlFlow::Continue(Some(b"new".to_vec()))
    );
}
