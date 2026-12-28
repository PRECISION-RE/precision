use crate::common::{Project, assert_request, attribution, input, name_claim, person};
use precision_attribution::TrackingLevel;
use precision_claims::{ConflictAcknowledgement, Policy, SourceClass, resolve};
use precision_journal::{AppendOutcome, JournalError, Sequence};
use precision_project_format::{
    ConflictFile, ConflictFileError, ProjectFile, RecordFileError, TreeImport, TreeReader,
    replace_file,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use std::{collections::BTreeMap, fs};

fn review(address: u64, author: &str, level: TrackingLevel) -> ConflictAcknowledgement {
    let mut claims = vec![
        name_claim(address, "first", SourceClass::AnalysisHeuristic),
        name_claim(address, "second", SourceClass::AnalysisHeuristic),
    ];
    claims.sort_unstable_by_key(precision_claims::Claim::id);
    let policy = Policy::default();
    let resolved = resolve(&claims, &policy, &[input()]);
    let conflict = resolved.conflicts()[0].clone();
    ConflictAcknowledgement::builder()
        .policy(policy.for_fact(&conflict.fact()).clone())
        .conflict(conflict)
        .claims(claims)
        .reviewed_by(attribution(level, "cli", author))
        .build()
        .unwrap()
}
fn file(address: u64, author: &str, level: TrackingLevel) -> ConflictFile {
    let review = review(address, author, level);
    ConflictFile::new(review.conflict().id(), [review]).unwrap()
}
fn write(project: &Project, file: &ConflictFile) {
    replace_file(
        &project.root().join(file.path().relative_path()),
        &file.to_bytes().unwrap(),
    )
    .unwrap();
}
fn imported(project: &Project) -> TreeImport {
    TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap()
}
fn import(project: &Project) -> AppendOutcome {
    project
        .journal
        .import_external(&imported(project), None, person())
        .unwrap()
        .continue_value()
        .expect("import completed")
}

#[test]
fn historical_review_import_retains_original_tracking_and_leaves_current_claims_unchanged() {
    for level in [
        TrackingLevel::Complete,
        TrackingLevel::Reduced,
        TrackingLevel::Minimal,
    ] {
        let project = Project::new();
        let claim = name_claim(0x1000, "retained", SourceClass::HumanDecision);
        project
            .journal
            .append(&assert_request(std::slice::from_ref(&claim)))
            .unwrap()
            .continue_value()
            .expect("append completed");
        let original = project.journal.entity(claim.content().element()).unwrap();
        let history = file(0x2000, "reviewer", level);
        write(&project, &history);
        let events = project.journal.subscribe();
        let outcome = import(&project);
        assert_eq!(outcome.sequence(), Some(Sequence::new(2)));
        assert_eq!(
            project.journal.conflict_file(history.conflict()).unwrap(),
            history
        );
        assert_eq!(
            project.journal.entity(claim.content().element()).unwrap(),
            original
        );
        let event = events.recv().unwrap();
        assert_eq!(event.conflicts(), [history.conflict()]);
        assert_eq!(event.elements(), []);
        let entry = project.journal.entry(Sequence::new(2)).unwrap().unwrap();
        assert_eq!(entry.conflicts().len(), 1);
        assert_eq!(
            entry.conflicts()[0].before_file().unwrap(),
            ConflictFile::empty(history.conflict())
        );
        assert_eq!(entry.conflicts()[0].after_file().unwrap(), history);
        assert_eq!(entry.attribution(), &person());
        assert_eq!(
            history.acknowledgements()[0].reviewed_by(),
            &attribution(level, "cli", "reviewer")
        );
        assert_eq!(import(&project), AppendOutcome::Unchanged);
        let project = project.reopened();
        let snapshot = project
            .journal
            .conflict_snapshot()
            .unwrap()
            .continue_value()
            .expect("conflict snapshot completed");
        assert_eq!(snapshot.arbitration().sequence(), Sequence::new(2));
        assert_eq!(snapshot.files(), [history]);
    }
}

#[test]
fn review_undo_redo_and_checkpoint_trees_retain_complete_preimages() {
    let project = Project::new();
    let history = file(0x1000, "alice", TrackingLevel::Complete);
    write(&project, &history);
    import(&project);
    let identity = ProjectFile::Conflict(history.path());
    assert!(
        !project
            .journal
            .tree_through(Sequence::NONE)
            .unwrap()
            .contains_key(&identity)
    );
    assert_eq!(
        project.journal.tree_through(Sequence::new(1)).unwrap()[&identity],
        history.to_bytes().unwrap()
    );
    project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert!(
        project
            .journal
            .conflict_file(history.conflict())
            .unwrap()
            .is_empty()
    );
    assert!(!project.root().join(history.path().relative_path()).exists());
    assert_eq!(
        project.journal.tree_through(Sequence::new(1)).unwrap()[&identity],
        history.to_bytes().unwrap()
    );
    project
        .journal
        .revert(Sequence::new(2), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(
        project.journal.conflict_file(history.conflict()).unwrap(),
        history
    );
    assert_eq!(
        fs::read(project.root().join(history.path().relative_path())).unwrap(),
        history.to_bytes().unwrap()
    );
}

#[test]
fn external_review_changes_and_deletion_are_reversible_and_stale_undo_is_refused() {
    let project = Project::new();
    let first = file(0x1000, "alice", TrackingLevel::Complete);
    write(&project, &first);
    import(&project);
    let second = file(0x1000, "bob", TrackingLevel::Complete);
    write(&project, &second);
    import(&project);
    assert!(matches!(
        project.journal.revert(Sequence::new(1), None, person()),
        Err(JournalError::RevertConflict {
            file: ProjectFile::Conflict(_),
            ..
        })
    ));
    fs::remove_file(project.root().join(second.path().relative_path())).unwrap();
    import(&project);
    assert!(
        project
            .journal
            .conflict_file(first.conflict())
            .unwrap()
            .is_empty()
    );
    project
        .journal
        .revert(Sequence::new(3), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(
        project.journal.conflict_file(first.conflict()).unwrap(),
        second
    );
}

#[test]
fn malformed_review_files_and_rejected_directories_preserve_indexed_history() {
    let project = Project::new();
    let original = file(0x1000, "alice", TrackingLevel::Complete);
    write(&project, &original);
    import(&project);
    let path = project.root().join(original.path().relative_path());
    fs::write(&path, b"malformed\n").unwrap();
    let tree = imported(&project);
    assert_eq!(tree.rejected().len(), 1);
    assert_eq!(
        project
            .journal
            .import_external(&tree, None, person())
            .unwrap()
            .continue_value()
            .expect("import completed"),
        AppendOutcome::Unchanged
    );
    assert_eq!(
        project.journal.conflict_file(original.conflict()).unwrap(),
        original
    );
    let directory = project.root().join("precision/conflicts");
    fs::rename(&directory, project.root().join("saved-conflicts")).unwrap();
    fs::write(&directory, b"unreadable directory").unwrap();
    let tree = imported(&project);
    assert_eq!(tree.rejected().len(), 1);
    assert_eq!(
        project
            .journal
            .import_external(&tree, None, person())
            .unwrap()
            .continue_value()
            .expect("import completed"),
        AppendOutcome::Unchanged
    );
    assert_eq!(
        project.journal.conflict_file(original.conflict()).unwrap(),
        original
    );
    assert_eq!(fs::read(&directory).unwrap(), b"unreadable directory");
}

#[test]
fn rejected_entity_directories_preserve_claims_through_the_shared_refusal_owner() {
    let project = Project::new();
    let claim = name_claim(0x1000, "kept", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let directory = project.root().join("precision/entities");
    fs::rename(&directory, project.root().join("saved-entities")).unwrap();
    fs::write(&directory, b"unreadable directory").unwrap();
    assert_eq!(import(&project), AppendOutcome::Unchanged);
    assert_eq!(
        project
            .journal
            .entity(claim.content().element())
            .unwrap()
            .claims(),
        [claim]
    );
}

#[test]
fn refused_review_growth_rolls_back_the_whole_durable_import() {
    let project = Project::with_bounds(ResourceBounds::builder().project_record_count(1).build());
    let first = review(0x1000, "alice", TrackingLevel::Complete);
    let second = review(0x1000, "bob", TrackingLevel::Complete);
    let history = ConflictFile::new(first.conflict().id(), [first, second]).unwrap();
    let manifest = project.journal.manifest().unwrap();
    let tree = TreeImport::builder()
        .manifest(manifest)
        .entities(BTreeMap::new())
        .conflicts(BTreeMap::from([(history.conflict(), history.clone())]))
        .rejected(Vec::new())
        .build();
    assert!(matches!(
        project.journal.import_external(&tree, None, person()),
        Err(JournalError::ConflictFile(ConflictFileError::File(
            RecordFileError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectRecordCount,
                ..
            })
        )))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    assert!(
        project
            .journal
            .conflict_file(history.conflict())
            .unwrap()
            .is_empty()
    );
    assert!(!project.root().join(history.path().relative_path()).exists());
}

#[test]
fn journal_entries_without_review_changes_keep_their_original_canonical_shape() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "kept",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let entry = project.journal.entry(Sequence::new(1)).unwrap().unwrap();
    let json = serde_json::to_value(&entry).unwrap();
    assert!(json.get("conflicts").is_none());
    let bytes = precision_project_format::encode_record(&entry).unwrap();
    let restored: precision_journal::JournalEntry =
        precision_project_format::decode_record(&bytes).unwrap();
    assert_eq!(restored, entry);
}

#[cfg(feature = "fault-injection")]
#[test]
fn pending_review_import_recovers_its_original_content_without_rewriting_claims() {
    use precision_journal::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION;
    let mut project = Project::new();
    let history = file(0x1000, "alice", TrackingLevel::Complete);
    write(&project, &history);
    project.journal =
        project
            .journal
            .with_cut_hook(std::sync::Arc::new(precision_cut_points::CutAt::new(
                JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
            )));
    assert!(matches!(
        project
            .journal
            .import_external(&imported(&project), None, person()),
        Err(JournalError::Cut(_))
    ));
    fs::remove_file(project.root().join(history.path().relative_path())).unwrap();
    let project = project.reopened();
    assert_eq!(
        project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed")
            .replayed(),
        [Sequence::new(1)]
    );
    assert_eq!(
        fs::read(project.root().join(history.path().relative_path())).unwrap(),
        history.to_bytes().unwrap()
    );
    assert_eq!(
        project
            .journal
            .conflict_snapshot()
            .unwrap()
            .continue_value()
            .expect("conflict snapshot completed")
            .files(),
        [history]
    );
}

#[cfg(feature = "fault-injection")]
#[test]
fn pending_review_recovery_refuses_divergent_user_content() {
    use precision_journal::{
        RecoveryConflict, constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
    };
    let mut project = Project::new();
    let history = file(0x1000, "alice", TrackingLevel::Complete);
    write(&project, &history);
    project.journal =
        project
            .journal
            .with_cut_hook(std::sync::Arc::new(precision_cut_points::CutAt::new(
                JOURNAL_COMMITTED_BEFORE_MATERIALIZATION,
            )));
    assert!(matches!(
        project
            .journal
            .import_external(&imported(&project), None, person()),
        Err(JournalError::Cut(_))
    ));
    let path = project.root().join(history.path().relative_path());
    fs::write(&path, b"external work\n").unwrap();
    let project = project.reopened();
    assert!(
        matches!(project.recover(), Err(JournalError::Recovery(source)) if matches!(*source,
        RecoveryConflict::FileDiverged { file: ProjectFile::Conflict(_), .. }))
    );
    assert_eq!(fs::read(path).unwrap(), b"external work\n");
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::NONE
    );
}
