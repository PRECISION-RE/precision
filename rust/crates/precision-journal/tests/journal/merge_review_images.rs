use std::error::Error;

use precision_attribution::{TrackedAttribution, TrackingLevel};
use precision_journal::{
    AppendOutcome, ContentDigest, JournalEntry, JournalError, MergeReviewChange, OperationKind,
    Sequence,
};
use precision_project_format::{
    ClaimState, MergeRecordError, MergeResolution, MergeReview, MergeReviewError, MergeReviewFile,
    MergeReviewFileError, ProjectFile, TreeReader, decode_record, encode_record, replace_file,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

use crate::common::{Project, attribution, claim_deletion_record, person};

fn review_file(address: u64, author: &str, resolution: Option<MergeResolution>) -> MergeReviewFile {
    let record = claim_deletion_record(address, ClaimState::Retracted);
    let id = record.identity().unwrap();
    let review = MergeReview::builder()
        .record(record)
        .reviewed_by(attribution(TrackingLevel::Complete, "reviewer", author))
        .maybe_resolution(resolution)
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    MergeReviewFile::new(id, [review]).unwrap()
}

fn external() -> TrackedAttribution {
    attribution(TrackingLevel::Complete, "git-import", "external author")
}

fn write_review(project: &Project, file: &MergeReviewFile) {
    replace_file(
        &project.root().join(file.path().relative_path()),
        &file.to_bytes().unwrap(),
    )
    .unwrap();
}

fn import(project: &Project) -> AppendOutcome {
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    assert!(tree.rejected().is_empty());
    project
        .journal
        .import_external(&tree, None, external())
        .unwrap()
        .continue_value()
        .expect("import completed")
}

fn bound_cause(error: &JournalError) -> &ResourceBoundError {
    let mut cause: &(dyn Error + 'static) = error;
    loop {
        if let Some(bound) = cause.downcast_ref::<ResourceBoundError>() {
            return bound;
        }
        cause = cause
            .source()
            .expect("the original bound refusal must remain walkable");
    }
}

#[test]
fn externally_imported_merge_reviews_remain_in_the_canonical_journal_tree() {
    let project = Project::new();
    let record = claim_deletion_record(0x1000, ClaimState::Retracted);
    let id = record.identity().unwrap();
    let review = MergeReview::builder()
        .record(record)
        .reviewed_by(person())
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    let file = MergeReviewFile::new(id, [review]).unwrap();
    let bytes = file.to_bytes().unwrap();
    replace_file(&project.root().join(file.path().relative_path()), &bytes).unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    assert!(tree.rejected().is_empty());
    assert_eq!(tree.merge_reviews().get(&id), Some(&file));
    let outcome = project
        .journal
        .import_external(&tree, None, person())
        .unwrap()
        .continue_value()
        .expect("import completed");
    let AppendOutcome::Committed { sequence } = outcome else {
        panic!("a new immutable merge-review file must be imported into the journal")
    };
    assert_eq!(
        project
            .journal
            .tree_through(sequence)
            .unwrap()
            .get(&ProjectFile::MergeReview(file.path())),
        Some(&bytes)
    );
}

#[test]
fn complete_review_images_retain_original_reviewer_and_action_bytes() {
    let before = review_file(0x1000, "first", None);
    let after = review_file(
        0x1000,
        "second",
        Some(MergeResolution::Claim {
            state: ClaimState::Absent,
        }),
    );
    let change = MergeReviewChange::between(&before, &after);
    assert_eq!(change.record(), before.record());
    assert_eq!(change.before_file().unwrap(), before);
    assert_eq!(change.after_file().unwrap(), after);
    assert_eq!(
        change.before_digest().unwrap(),
        ContentDigest::of(&before.to_bytes().unwrap())
    );
    assert_eq!(
        change.after_digest().unwrap(),
        ContentDigest::of(&after.to_bytes().unwrap())
    );
    let bytes = encode_record(&change).unwrap();
    assert_eq!(decode_record::<MergeReviewChange>(&bytes).unwrap(), change);
    let foreign = review_file(0x2000, "foreign", None);
    for (before, after, before_invalid) in [
        (foreign.reviews().to_vec(), vec![], true),
        (vec![], foreign.reviews().to_vec(), false),
    ] {
        let change = MergeReviewChange::builder()
            .record(change.record())
            .before(before)
            .after(after)
            .build();
        let error = if before_invalid {
            change.before_file().unwrap_err()
        } else {
            change.after_file().unwrap_err()
        };
        assert!(matches!(
            error,
            MergeReviewFileError::ForeignRecord { line: 0, .. }
        ));
    }
}

#[test]
fn review_import_is_attributed_idempotent_reversible_and_visible_in_historical_trees() {
    let project = Project::new();
    let events = project.journal.subscribe();
    let file = review_file(
        0x1000,
        "original reviewer",
        Some(MergeResolution::Claim {
            state: ClaimState::Retracted,
        }),
    );
    write_review(&project, &file);
    let sequence = import(&project).sequence().unwrap();
    let event = events.recv().unwrap();
    assert_eq!(event.merge_reviews(), [file.record()]);
    assert_eq!(event.conflicts(), []);
    assert_eq!(event.attribution(), &external());
    let entry = project.journal.entry(sequence).unwrap().unwrap();
    assert_eq!(entry.operation(), OperationKind::ExternalImport);
    assert_eq!(entry.attribution(), &external());
    assert_eq!(entry.merge_reviews().len(), 1);
    assert!(entry.merge_reviews()[0].before_file().unwrap().is_empty());
    assert_eq!(entry.merge_reviews()[0].after_file().unwrap(), file);
    assert_eq!(
        project.journal.merge_review_file(file.record()).unwrap(),
        file
    );
    let path = ProjectFile::MergeReview(file.path());
    assert!(
        !project
            .journal
            .tree_through(Sequence::NONE)
            .unwrap()
            .contains_key(&path)
    );
    let undo = project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert!(!project.root().join(file.path().relative_path()).exists());
    assert!(
        project
            .journal
            .merge_review_file(file.record())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        project.journal.tree_through(sequence).unwrap().get(&path),
        Some(&file.to_bytes().unwrap())
    );
    project
        .journal
        .revert(undo, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    let project = project.reopened();
    assert_eq!(
        project.journal.merge_review_file(file.record()).unwrap(),
        file
    );
    let last = project.journal.last_sequence().unwrap();
    assert_eq!(import(&project), AppendOutcome::Unchanged);
    assert_eq!(project.journal.last_sequence().unwrap(), last);
    let mut predecessor = serde_json::to_value(entry).unwrap();
    predecessor.as_object_mut().unwrap().remove("merge_reviews");
    let bytes = encode_record(&predecessor).unwrap();
    let entry: JournalEntry = decode_record(&bytes).unwrap();
    assert_eq!(entry.merge_reviews(), []);
    assert_eq!(encode_record(&entry).unwrap(), bytes);
}

#[test]
fn an_external_review_removal_is_undoable_after_restart() {
    let project = Project::new();
    let file = review_file(0x1000, "reviewer", None);
    write_review(&project, &file);
    import(&project);
    std::fs::remove_file(project.root().join(file.path().relative_path())).unwrap();
    let sequence = import(&project).sequence().unwrap();
    let project = project.reopened();
    assert!(
        project
            .journal
            .merge_review_file(file.record())
            .unwrap()
            .is_empty()
    );
    project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(
        project.journal.merge_review_file(file.record()).unwrap(),
        file
    );
    assert_eq!(
        std::fs::read(project.root().join(file.path().relative_path())).unwrap(),
        file.to_bytes().unwrap()
    );
}

#[test]
fn a_changed_review_refuses_both_physical_overwrite_and_stale_inverse() {
    let project = Project::new();
    let first = review_file(0x1000, "first", None);
    let second = review_file(0x1000, "second", None);
    write_review(&project, &first);
    let original = import(&project).sequence().unwrap();
    write_review(&project, &second);
    assert!(matches!(
        project.journal.revert(original, None, person()),
        Err(JournalError::PreImageDiverged(_))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), original);
    let changed = import(&project).sequence().unwrap();
    assert!(
        matches!(project.journal.revert(original, None, person()), Err(JournalError::RevertConflict { target, file }) if target == original && file == ProjectFile::MergeReview(first.path()))
    );
    assert_eq!(project.journal.last_sequence().unwrap(), changed);
    assert_eq!(
        project.journal.merge_review_file(second.record()).unwrap(),
        second
    );
    assert_eq!(
        std::fs::read(project.root().join(second.path().relative_path())).unwrap(),
        second.to_bytes().unwrap()
    );
}

#[test]
fn refused_review_content_keeps_its_last_indexed_image_while_other_files_import() {
    let project = Project::new();
    let first = review_file(0x1000, "retained", None);
    write_review(&project, &first);
    import(&project);
    let path = project.root().join(first.path().relative_path());
    let refused = b"invalid immutable review\n";
    replace_file(&path, refused).unwrap();
    let second = review_file(0x2000, "new", None);
    write_review(&project, &second);
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    assert_eq!(tree.rejected().len(), 1);
    let outcome = project
        .journal
        .import_external(&tree, None, external())
        .unwrap()
        .continue_value()
        .expect("import completed");
    assert!(matches!(outcome, AppendOutcome::Committed { .. }));
    assert_eq!(
        project.journal.merge_review_file(first.record()).unwrap(),
        first
    );
    assert_eq!(
        project.journal.merge_review_file(second.record()).unwrap(),
        second
    );
    assert_eq!(std::fs::read(path).unwrap(), refused);
}

#[test]
fn complete_postimages_and_retained_preimages_obey_the_review_file_budget() {
    let mut project = Project::new();
    let first = review_file(0x1000, "first", None);
    let second = review_file(0x1000, "second", None);
    let file = MergeReviewFile::new(
        first.record(),
        first.reviews().iter().chain(second.reviews()).cloned(),
    )
    .unwrap();
    write_review(&project, &file);
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    let bounds = ResourceBounds::builder().project_record_count(1).build();
    project.journal = project.journal.with_bounds(bounds);
    let error = project
        .journal
        .import_external(&tree, None, external())
        .unwrap_err();
    let expected = ResourceBoundError::LimitReached {
        bound: ResourceBound::ProjectRecordCount,
        limit: 1,
        attempted: 2,
    };
    assert_eq!(bound_cause(&error), &expected);
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    assert!(
        project
            .journal
            .merge_review_file(file.record())
            .unwrap()
            .is_empty()
    );
    project.journal = project.journal.with_bounds(ResourceBounds::default());
    import(&project);
    std::fs::remove_file(project.root().join(file.path().relative_path())).unwrap();
    let removal = import(&project).sequence().unwrap();
    project.journal = project.journal.with_bounds(bounds);
    assert!(
        project
            .journal
            .merge_review_file(file.record())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        bound_cause(&project.journal.entry(removal).unwrap_err()),
        &expected
    );
    assert_eq!(
        bound_cause(&project.journal.revert(removal, None, person()).unwrap_err()),
        &expected
    );
    assert_eq!(project.journal.last_sequence().unwrap(), removal);
    assert!(!project.root().join(file.path().relative_path()).exists());
}

#[test]
fn malformed_review_index_keys_are_distinct_refusals_before_schema_publication() {
    use precision_journal::constants::{MERGE_REVIEWS_TABLE, SCHEMA_KEY, STATE_TABLE};
    for (key, encoding) in [(vec![0xff], true), (b"not-a-canonical-id".to_vec(), false)] {
        let directory = tempfile::tempdir().unwrap();
        let path = Project::store_path(&directory);
        let store = RedbStore::open(&path).unwrap();
        let mut writer = store.write().unwrap();
        writer
            .put(MERGE_REVIEWS_TABLE, &key, b"unreadable content")
            .unwrap();
        writer.commit().unwrap();
        let error = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
            .unwrap_err();
        match error {
            JournalError::MergeReviewKeyEncoding(source) if encoding => {
                assert_eq!(source.valid_up_to(), 0);
            }
            JournalError::MergeReviewKeyIdentity(_) if !encoding => {}
            other => panic!("exact key refusal required: {other:?}"),
        }
        let store = RedbStore::open(&path).unwrap();
        let reader = store.read().unwrap();
        assert_eq!(reader.get(STATE_TABLE, SCHEMA_KEY).unwrap(), None);
        assert_eq!(
            reader.get(MERGE_REVIEWS_TABLE, &key).unwrap().unwrap(),
            b"unreadable content"
        );
    }
}

#[test]
fn schema_review_admission_preserves_the_nested_semantic_cause_and_line() {
    use precision_journal::constants::{MERGE_REVIEWS_TABLE, SCHEMA_KEY, STATE_TABLE};
    let directory = tempfile::tempdir().unwrap();
    let path = Project::store_path(&directory);
    let file = review_file(0x1000, "original", None);
    let mut value = serde_json::to_value(&file.reviews()[0]).unwrap();
    value["merge_review"]["record"]["merge"]["base"] = serde_json::json!("absent");
    let mut bytes = encode_record(&value).unwrap();
    bytes.push(b'\n');
    let store = RedbStore::open(&path).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(
            MERGE_REVIEWS_TABLE,
            file.record().to_string().as_bytes(),
            &bytes,
        )
        .unwrap();
    writer.commit().unwrap();
    let error = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap_err();
    assert!(
        matches!(&error, JournalError::CorruptMergeReviewIndex { record, .. } if *record == file.record())
    );
    let file_error = error
        .source()
        .unwrap()
        .downcast_ref::<MergeReviewFileError>()
        .unwrap();
    assert!(matches!(
        file_error,
        MergeReviewFileError::Review { line: 1, .. }
    ));
    let review_error = file_error
        .source()
        .unwrap()
        .downcast_ref::<MergeReviewError>()
        .unwrap();
    assert!(matches!(
        review_error,
        MergeReviewError::Evidence(MergeRecordError::ClaimBaseAbsent)
    ));
    assert!(matches!(
        review_error
            .source()
            .unwrap()
            .downcast_ref::<MergeRecordError>(),
        Some(MergeRecordError::ClaimBaseAbsent)
    ));
    let store = RedbStore::open(&path).unwrap();
    assert_eq!(
        store.read().unwrap().get(STATE_TABLE, SCHEMA_KEY).unwrap(),
        None
    );
}

#[cfg(feature = "fault-injection")]
#[test]
fn pending_review_replay_checks_complete_preimages_before_restoring_absent_files() {
    use precision_cut_points::CutAt;
    use precision_journal::RecoveryConflict;
    use precision_journal::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION;
    use std::sync::Arc;
    let mut project = Project::new();
    let first = review_file(0x1000, "first", None);
    let second = review_file(0x1000, "different", None);
    write_review(&project, &first);
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    let hook = Arc::new(CutAt::new(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION));
    project.journal = project.journal.with_cut_hook(hook.clone());
    assert!(matches!(
        project.journal.import_external(&tree, None, external()),
        Err(JournalError::Cut(_))
    ));
    assert_eq!(hook.hits(), 1);
    let pending = project.journal.last_sequence().unwrap();
    let project = project.reopened();
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::NONE
    );
    write_review(&project, &second);
    assert!(
        matches!(project.recover(), Err(JournalError::Recovery(source)) if matches!(source.as_ref(), RecoveryConflict::FileDiverged { sequence, file, .. } if *sequence == pending && *file == ProjectFile::MergeReview(first.path())))
    );
    assert_eq!(
        std::fs::read(project.root().join(first.path().relative_path())).unwrap(),
        second.to_bytes().unwrap()
    );
    std::fs::remove_file(project.root().join(first.path().relative_path())).unwrap();
    assert_eq!(
        project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed")
            .replayed(),
        [pending]
    );
    assert_eq!(
        std::fs::read(project.root().join(first.path().relative_path())).unwrap(),
        first.to_bytes().unwrap()
    );
    assert_eq!(
        project.journal.merge_review_file(first.record()).unwrap(),
        first
    );
    assert_eq!(
        project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed")
            .replayed(),
        []
    );
}

#[cfg(feature = "fault-injection")]
#[test]
fn a_partial_review_removal_recovers_and_its_inverse_restores_both_files() {
    use precision_cut_points::CutAt;
    use precision_journal::constants::MATERIALIZATION_PARTIAL;
    use std::sync::Arc;

    let mut project = Project::new();
    let files = [
        review_file(0x1000, "first", None),
        review_file(0x2000, "second", None),
    ];
    for file in &files {
        write_review(&project, file);
    }
    let original = import(&project).sequence().unwrap();
    let hook = Arc::new(CutAt::new(MATERIALIZATION_PARTIAL));
    project.journal = project.journal.with_cut_hook(hook.clone());
    assert!(matches!(
        project.journal.revert(original, None, person()),
        Err(JournalError::Cut(_))
    ));
    assert_eq!(hook.hits(), 1);
    assert_eq!(
        files
            .iter()
            .filter(|file| project.root().join(file.path().relative_path()).exists())
            .count(),
        1
    );
    let pending = project.journal.last_sequence().unwrap();
    let project = project.reopened();
    assert_eq!(project.journal.materialized_through().unwrap(), original);
    assert_eq!(
        project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed")
            .replayed(),
        [pending]
    );
    for file in &files {
        assert!(!project.root().join(file.path().relative_path()).exists());
        assert!(
            project
                .journal
                .merge_review_file(file.record())
                .unwrap()
                .is_empty()
        );
    }
    project
        .journal
        .revert(pending, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    for file in &files {
        assert_eq!(
            project.journal.merge_review_file(file.record()).unwrap(),
            *file
        );
        assert_eq!(
            std::fs::read(project.root().join(file.path().relative_path())).unwrap(),
            file.to_bytes().unwrap()
        );
    }
}
