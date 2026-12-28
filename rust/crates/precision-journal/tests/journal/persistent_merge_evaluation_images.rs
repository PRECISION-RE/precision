use precision_claims::SourceClass;
use precision_journal::{AppendOutcome, Sequence};
use precision_project_format::{
    EntityFile, EntityMergeEvaluation, HistoricalMergeFailure, ManifestMergeEvaluation,
    ManifestMergeRecords, MergeEvidence, MergeProvenance, MergeRecord, MergeResolution,
    MergeReview, MergeReviewFile, ProjectFile, ProjectManifest, ProjectMergeFindings, TreeReader,
    replace_file,
};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{ProjectTreeWalk, RevisionId};

use crate::common::{Project, element, input, manifest_bytes, name_claim, person};

fn origin() -> MergeProvenance {
    serde_json::from_value(serde_json::json!({
        "merge": "c".repeat(40), "parents": ["a".repeat(40), "b".repeat(40)],
        "author": null, "committer": null, "recompute_version": "0.0.21",
    }))
    .unwrap()
}

fn evaluated_files() -> (EntityFile, ProjectManifest) {
    let bounds = ResourceBounds::default();
    let claim = name_claim(0x1000, "historical name", SourceClass::AnalysisHeuristic);
    let base = EntityFile::builder()
        .element(element(0x1000))
        .claims([claim.clone()])
        .build()
        .unwrap();
    let changed = EntityFile::builder()
        .element(base.element())
        .claims([claim.retracted()])
        .build()
        .unwrap();
    let absent = EntityFile::empty(base.element());
    let evaluated =
        EntityMergeEvaluation::evaluate(Some(&base), &absent, &[&changed], &absent, &bounds)
            .unwrap();
    let entity = EntityFile::builder()
        .element(base.element())
        .claims([])
        .records(evaluated.findings(&origin(), &bounds).unwrap())
        .build()
        .unwrap();
    let base = ProjectManifest::builder().build();
    let changed = ProjectManifest::builder().inputs(vec![input()]).build();
    let evaluated =
        ManifestMergeEvaluation::evaluate(Some(&base), &changed, &[&base], &base, &bounds).unwrap();
    let manifest = base.with_merge_records(
        ManifestMergeRecords::new(evaluated.findings(&origin(), &bounds).unwrap()).unwrap(),
    );
    (entity, manifest)
}

fn import(project: &Project) -> AppendOutcome {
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
}

#[test]
fn produced_entity_and_manifest_findings_survive_import_undo_redo_and_restart() {
    let project = Project::new();
    let (entity, manifest) = evaluated_files();
    let entity_bytes = entity.to_bytes().unwrap();
    let recorded_manifest = manifest.to_bytes().unwrap();
    replace_file(&project.file_of(0x1000), &entity_bytes).unwrap();
    replace_file(
        &project.root().join(ProjectFile::manifest_path()),
        &recorded_manifest,
    )
    .unwrap();
    let sequence = import(&project).sequence().unwrap();
    assert_eq!(entity.records().len(), 1);
    assert_eq!(entity.claims(), []);
    assert_eq!(manifest.merge_records().records().len(), 1);
    assert_eq!(project.journal.entity(entity.element()).unwrap(), entity);
    assert_eq!(project.journal.manifest().unwrap(), manifest);
    let entry = project.journal.entry(sequence).unwrap().unwrap();
    assert_eq!(entry.attribution(), &person());
    assert_eq!(entry.changes()[0].after_file().unwrap(), entity);
    assert_eq!(entry.manifest().unwrap().after(), &manifest);
    let entity_path = ProjectFile::Entity(entity.path());
    let historical = project.journal.tree_through(sequence).unwrap();
    assert_eq!(historical.get(&entity_path), Some(&entity_bytes));
    assert_eq!(
        historical.get(&ProjectFile::Manifest),
        Some(&recorded_manifest)
    );
    assert!(
        !project
            .journal
            .tree_through(Sequence::NONE)
            .unwrap()
            .contains_key(&entity_path)
    );
    let undo = project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert!(project.read_file(0x1000).is_none());
    assert!(
        project
            .journal
            .manifest()
            .unwrap()
            .merge_records()
            .is_empty()
    );
    project
        .journal
        .revert(undo, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    let project = project.reopened();
    assert_eq!(project.read_file(0x1000), Some(entity_bytes));
    assert_eq!(manifest_bytes(&project), Some(recorded_manifest));
    assert_eq!(project.journal.entity(entity.element()).unwrap(), entity);
    assert_eq!(project.journal.manifest().unwrap(), manifest);
    let last = project.journal.last_sequence().unwrap();
    assert_eq!(import(&project), AppendOutcome::Unchanged);
    assert_eq!(project.journal.last_sequence().unwrap(), last);
}

#[test]
fn immutable_input_finding_review_and_record_removal_are_jointly_reversible() {
    let project = Project::new();
    let (_, manifest) = evaluated_files();
    let path = project.root().join(ProjectFile::manifest_path());
    replace_file(&path, &manifest.to_bytes().unwrap()).unwrap();
    import(&project).sequence().unwrap();
    let record = manifest.merge_records().records()[0].clone();
    let review = MergeReview::builder()
        .record(record.clone())
        .reviewed_by(person())
        .resolution(MergeResolution::Input { present: false })
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    let file = MergeReviewFile::new(record.identity().unwrap(), [review]).unwrap();
    let review_path = project.root().join(file.path().relative_path());
    let resolved = ProjectManifest::builder().build();
    replace_file(&path, &resolved.to_bytes().unwrap()).unwrap();
    replace_file(&review_path, &file.to_bytes().unwrap()).unwrap();
    let sequence = import(&project).sequence().unwrap();
    assert_eq!(project.journal.manifest().unwrap(), resolved);
    assert_eq!(
        project.journal.merge_review_file(file.record()).unwrap(),
        file
    );
    let entry = project.journal.entry(sequence).unwrap().unwrap();
    assert_eq!(entry.manifest().unwrap().before(), &manifest);
    assert_eq!(entry.manifest().unwrap().after(), &resolved);
    assert_eq!(entry.merge_reviews().len(), 1);
    assert_eq!(entry.merge_reviews()[0].after_file().unwrap(), file);
    let undo = project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert_eq!(project.journal.manifest().unwrap(), manifest);
    assert!(!review_path.exists());
    project
        .journal
        .revert(undo, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    let project = project.reopened();
    assert_eq!(project.journal.manifest().unwrap(), resolved);
    assert_eq!(
        project.journal.merge_review_file(file.record()).unwrap(),
        file
    );
    assert_eq!(
        std::fs::read(&review_path).unwrap(),
        file.to_bytes().unwrap()
    );
    assert_eq!(import(&project), AppendOutcome::Unchanged);
}

#[test]
fn project_aggregate_and_its_complete_acknowledgement_survive_undo_redo_and_restart() {
    let bounds = ResourceBounds::default();
    let (entity, manifest) = evaluated_files();
    let leaves = entity
        .records()
        .iter()
        .chain(manifest.merge_records().records())
        .cloned()
        .collect();
    let walk = |digit: char| {
        ProjectTreeWalk::builder()
            .root(RevisionId::new(digit.to_string().repeat(40)).unwrap())
            .completion(std::ops::ControlFlow::Continue(()))
            .build()
    };
    let grouped = ProjectMergeFindings::new(
        &[walk('a'), walk('b')],
        &walk('a'),
        leaves,
        &origin(),
        &bounds,
    )
    .unwrap();
    assert_eq!(grouped.records().len(), 1);
    let manifest =
        manifest.with_merge_records(ManifestMergeRecords::new(grouped.records().to_vec()).unwrap());
    assert_manifest_review_survives_undo_and_restart(&manifest);
}

#[test]
fn not_evaluable_record_and_attention_review_survive_import_undo_redo_and_restart() {
    let record = MergeRecord::builder()
        .merge(MergeEvidence::NotEvaluable {
            failure: Box::new(HistoricalMergeFailure::ManifestAbsent {
                revision: origin().merge().clone(),
            }),
            resource: None,
        })
        .provenance(vec![origin()])
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap();
    let manifest = ProjectManifest::builder()
        .merge_records(ManifestMergeRecords::new(vec![record]).unwrap())
        .build();
    assert_manifest_review_survives_undo_and_restart(&manifest);
}

fn assert_manifest_review_survives_undo_and_restart(manifest: &ProjectManifest) {
    let project = Project::new();
    let bounds = ResourceBounds::default();
    let path = project.root().join(ProjectFile::manifest_path());
    let bytes = manifest.to_bytes().unwrap();
    replace_file(&path, &bytes).unwrap();
    let imported = import(&project).sequence().unwrap();
    assert_eq!(&project.journal.manifest().unwrap(), manifest);
    assert_eq!(
        project
            .journal
            .tree_through(imported)
            .unwrap()
            .get(&ProjectFile::Manifest),
        Some(&bytes)
    );
    let undo = project
        .journal
        .revert(imported, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert!(
        project
            .journal
            .manifest()
            .unwrap()
            .merge_records()
            .is_empty()
    );
    project
        .journal
        .revert(undo, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    let project = project.reopened();
    assert_eq!(&project.journal.manifest().unwrap(), manifest);
    let record = manifest.merge_records().records()[0].clone();
    let review = MergeReview::builder()
        .record(record.clone())
        .reviewed_by(person())
        .bounds(&bounds)
        .build()
        .unwrap();
    let file = MergeReviewFile::new(record.identity().unwrap(), [review]).unwrap();
    let review_path = project.root().join(file.path().relative_path());
    let reviewed = manifest
        .clone()
        .with_merge_records(ManifestMergeRecords::default());
    replace_file(&path, &reviewed.to_bytes().unwrap()).unwrap();
    replace_file(&review_path, &file.to_bytes().unwrap()).unwrap();
    let acknowledged = import(&project).sequence().unwrap();
    let entry = project.journal.entry(acknowledged).unwrap().unwrap();
    assert_eq!(entry.attribution(), &person());
    assert_eq!(entry.manifest().unwrap().before(), manifest);
    assert_eq!(entry.manifest().unwrap().after(), &reviewed);
    assert_eq!(entry.merge_reviews()[0].after_file().unwrap(), file);
    let undo = project
        .journal
        .revert(acknowledged, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert_eq!(&project.journal.manifest().unwrap(), manifest);
    assert!(!review_path.exists());
    project
        .journal
        .revert(undo, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    let project = project.reopened();
    assert_eq!(project.journal.manifest().unwrap(), reviewed);
    assert_eq!(
        project.journal.merge_review_file(file.record()).unwrap(),
        file
    );
    assert_eq!(import(&project), AppendOutcome::Unchanged);
}
