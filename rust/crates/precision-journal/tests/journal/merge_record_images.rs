use precision_claims::SourceClass;
use precision_journal::{AppendOutcome, ContentDigest, EntityChange, Sequence};
use precision_project_format::{
    ClaimState, EntityFile, EntityPath, ProjectFile, TreeReader, decode_record, encode_record,
    replace_file,
};
use precision_resource_bounds::ResourceBounds;

use crate::common::{Project, assert_request, claim_deletion_record, element, name_claim, person};

fn record_file(kept: ClaimState) -> EntityFile {
    EntityFile::builder()
        .element(element(0x1000))
        .claims([])
        .records(vec![claim_deletion_record(0x1000, kept)])
        .build()
        .unwrap()
}

fn import_record_file(project: &Project, file: &EntityFile) -> Sequence {
    replace_file(&project.file_of(0x1000), &file.to_bytes().unwrap()).unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    assert!(tree.rejected().is_empty());
    project
        .journal
        .import_external(&tree, None, person())
        .unwrap()
        .continue_value()
        .expect("import completed")
        .sequence()
        .unwrap()
}

#[test]
fn complete_entity_images_and_their_digests_retain_record_only_content() {
    let before = record_file(ClaimState::Active);
    let after = record_file(ClaimState::Retracted);
    let change = EntityChange::between(&before, &after);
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
    let decoded: EntityChange = decode_record(&bytes).unwrap();
    assert_eq!(decoded, change);
    assert_eq!(decoded.before_file().unwrap(), before);
    assert_eq!(decoded.after_file().unwrap(), after);
}

#[test]
fn claims_only_predecessor_images_keep_their_exact_wire_bytes() {
    let claim = name_claim(0x1000, "existing", SourceClass::HumanDecision);
    let bytes = encode_record(&serde_json::json!({
        "element": element(0x1000), "before": [], "after": [claim]
    }))
    .unwrap();
    let change: EntityChange = decode_record(&bytes).unwrap();
    assert_eq!(encode_record(&change).unwrap(), bytes);
    assert!(change.before_file().unwrap().is_empty());
    assert_eq!(change.after_file().unwrap().records(), []);
}

#[test]
fn importing_record_only_content_survives_undo_redo_and_restart() {
    let project = Project::new();
    let file = record_file(ClaimState::Retracted);
    let sequence = import_record_file(&project, &file);
    assert_eq!(project.journal.entity(file.element()).unwrap(), file);
    assert_eq!(
        project.journal.entry(sequence).unwrap().unwrap().changes()[0]
            .after_file()
            .unwrap(),
        file
    );
    let path = ProjectFile::Entity(EntityPath::for_element(file.element()));
    assert!(
        !project
            .journal
            .tree_through(Sequence::NONE)
            .unwrap()
            .contains_key(&path)
    );
    assert_eq!(
        project.journal.tree_through(sequence).unwrap().get(&path),
        Some(&file.to_bytes().unwrap())
    );
    project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert!(project.read_file(0x1000).is_none());
    assert!(project.journal.entity(file.element()).unwrap().is_empty());
    project
        .journal
        .revert(sequence.next().unwrap(), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(project.read_file(0x1000).unwrap(), file.to_bytes().unwrap());
    assert!(
        !project
            .journal
            .tree_through(sequence.next().unwrap())
            .unwrap()
            .contains_key(&path)
    );
    assert_eq!(
        project.journal.tree_through(sequence).unwrap().get(&path),
        Some(&file.to_bytes().unwrap())
    );
    let project = project.reopened();
    assert_eq!(project.journal.entity(file.element()).unwrap(), file);
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    assert_eq!(
        project
            .journal
            .import_external(&tree, None, person())
            .unwrap()
            .continue_value()
            .expect("import completed"),
        AppendOutcome::Unchanged
    );
}

#[test]
fn an_external_record_only_file_removal_is_undoable_after_restart() {
    let project = Project::new();
    let file = record_file(ClaimState::Retracted);
    import_record_file(&project, &file);
    std::fs::remove_file(project.file_of(0x1000)).unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    let sequence = project
        .journal
        .import_external(&tree, None, person())
        .unwrap()
        .continue_value()
        .expect("import completed")
        .sequence()
        .unwrap();
    let project = project.reopened();
    assert!(project.journal.entity(file.element()).unwrap().is_empty());
    project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(project.read_file(0x1000).unwrap(), file.to_bytes().unwrap());
}

#[test]
fn an_oversized_retained_record_is_refused_before_the_import_becomes_durable() {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::error::Error;

    let mut project = Project::new();
    let file = record_file(ClaimState::Retracted);
    let bytes = file.to_bytes().unwrap();
    replace_file(&project.file_of(0x1000), &bytes).unwrap();
    let tree = TreeReader::new(&ResourceBounds::default())
        .read(&project.root())
        .unwrap();
    let record_size = u64::try_from(
        file.records()[0]
            .to_bytes_bounded(&ResourceBounds::default())
            .unwrap()
            .len(),
    )
    .unwrap();
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(record_size - 1)
        .build();
    project.journal = project.journal.with_bounds(bounds);
    let error = project
        .journal
        .import_external(&tree, None, person())
        .unwrap_err();
    let mut cause: &(dyn Error + 'static) = &error;
    loop {
        if let Some(bound) = cause.downcast_ref::<ResourceBoundError>() {
            assert_eq!(
                bound,
                &ResourceBoundError::LimitReached {
                    bound: ResourceBound::ProjectRecordSize,
                    limit: record_size - 1,
                    attempted: record_size
                }
            );
            break;
        }
        cause = cause
            .source()
            .expect("the original resource refusal must remain walkable");
    }
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    assert!(project.journal.entity(file.element()).unwrap().is_empty());
    assert_eq!(project.read_file(0x1000).unwrap(), bytes);
}

#[test]
fn a_claim_edit_preserves_existing_merge_records_and_undo_restores_the_record_only_file() {
    let project = Project::new();
    let file = record_file(ClaimState::Retracted);
    import_record_file(&project, &file);
    let claim = name_claim(0x1000, "another name", SourceClass::HumanDecision);
    let sequence = project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed")
        .sequence()
        .unwrap();
    let after = project.journal.entity(file.element()).unwrap();
    assert_eq!(after.claims(), [claim]);
    assert_eq!(after.records(), file.records());
    project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert_eq!(project.journal.entity(file.element()).unwrap(), file);
    assert_eq!(project.read_file(0x1000).unwrap(), file.to_bytes().unwrap());
}

#[cfg(feature = "fault-injection")]
#[test]
fn record_preimages_protect_crash_replay_and_preserve_the_complete_postimage() {
    use precision_cut_points::CutAt;
    use precision_journal::constants::JOURNAL_COMMITTED_BEFORE_MATERIALIZATION;
    use precision_journal::{JournalError, RecoveryConflict};
    use std::sync::Arc;

    let mut project = Project::new();
    let file = record_file(ClaimState::Retracted);
    import_record_file(&project, &file);
    let hook = Arc::new(CutAt::new(JOURNAL_COMMITTED_BEFORE_MATERIALIZATION));
    project.journal = project.journal.with_cut_hook(hook.clone());
    let claim = name_claim(0x1000, "after crash", SourceClass::HumanDecision);
    assert!(matches!(
        project
            .journal
            .append(&assert_request(std::slice::from_ref(&claim))),
        Err(JournalError::Cut(_))
    ));
    assert_eq!(hook.hits(), 1);
    assert_eq!(project.read_file(0x1000).unwrap(), file.to_bytes().unwrap());
    let expected = EntityFile::builder()
        .element(file.element())
        .claims([claim])
        .records(file.records().to_vec())
        .build()
        .unwrap();
    let pending = project.journal.last_sequence().unwrap();
    let project = project.reopened();
    let foreign = record_file(ClaimState::Active).to_bytes().unwrap();
    replace_file(&project.file_of(0x1000), &foreign).unwrap();
    assert!(
        matches!(project.recover(), Err(JournalError::Recovery(source)) if matches!(source.as_ref(), RecoveryConflict::FileDiverged { sequence, .. } if *sequence == pending))
    );
    assert_eq!(project.read_file(0x1000).unwrap(), foreign);
    replace_file(&project.file_of(0x1000), &file.to_bytes().unwrap()).unwrap();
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
        project.read_file(0x1000).unwrap(),
        expected.to_bytes().unwrap()
    );
    assert_eq!(project.journal.entity(file.element()).unwrap(), expected);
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
