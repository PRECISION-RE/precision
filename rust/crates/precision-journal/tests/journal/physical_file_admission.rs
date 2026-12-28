//! Physical tree bytes obey file bounds before append comparison and pending-entry recovery.

#[cfg(windows)]
mod constants;

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;

use precision_claims::{ConflictAcknowledgement, SourceClass};
use precision_journal::{AppendRequest, JournalError, ManifestEdit, Sequence};
#[cfg(windows)]
use precision_project_format::FileChangeRefusal;
use precision_project_format::{
    ConflictFile, EntityFile, ProjectFile, ProjectManifest, ReadError, TreeImport, replace_file,
};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{
    Project, assert_request, element, input, manifest_request, name_claim, person,
};
use crate::review_support::{conflicting_names, current_review, review_append};

/// The cause of the command that is recorded as `sequence` and not yet written to the tree.
fn unwritten(error: &JournalError, sequence: Sequence) -> &JournalError {
    let JournalError::Unwritten {
        sequence: recorded,
        source,
    } = error
    else {
        panic!("a recorded and unwritten entry required: {error:?}");
    };
    assert_eq!(*recorded, sequence);
    source
}

/// Asserts that a command is refused because the entry `sequence` before it cannot be written.
fn assert_blocked_by(refusal: &Result<impl std::fmt::Debug, JournalError>, sequence: Sequence) {
    assert!(
        matches!(refusal, Err(JournalError::PendingEntry { sequence: pending, .. }) if *pending == sequence),
        "{refusal:?}"
    );
}

fn assert_physical_bound(error: &JournalError, path: &Path, limit: u64) {
    let JournalError::PhysicalFileRead {
        path: found,
        source,
    } = error
    else {
        panic!("physical read refusal required: {error:?}");
    };
    assert_eq!(found, path);
    let bound = ResourceBoundError::LimitReached {
        bound: ResourceBound::ProjectFileSize,
        limit,
        attempted: limit + 1,
    };
    assert!(matches!(source, ReadError::Bound(found) if found == &bound));
    let read = error.source().unwrap().downcast_ref::<ReadError>().unwrap();
    assert_eq!(
        read.source().unwrap().downcast_ref::<ResourceBoundError>(),
        Some(&bound)
    );
}

fn assert_pending_file_admission(
    project: Project,
    request: &AppendRequest,
    file: ProjectFile,
    expected: &[u8],
) {
    let path = project.root().join(file.relative_path());
    let original = match fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("fixture read failed: {error}"),
    };
    let limit = expected.len().max(original.as_ref().map_or(0, Vec::len)) as u64;
    let bounds = ResourceBounds::builder()
        .project_file_size_bytes(limit)
        .build();
    let mut project = project.reopened_with_bounds(bounds);
    let previous = project.journal.last_sequence().unwrap();
    let watermark = project.journal.materialized_through().unwrap();
    let events = project.journal.subscribe();
    let oversized = vec![b'x'; usize::try_from(limit + 1).unwrap()];
    replace_file(&path, &oversized).unwrap();

    let error = project.journal.append(request).unwrap_err();
    let pending = project.journal.last_sequence().unwrap();
    assert_physical_bound(unwritten(&error, pending), &path, limit);
    assert_ne!(pending, previous);
    let entry = project.journal.entry(pending).unwrap().unwrap();
    assert_eq!(project.journal.materialized_through().unwrap(), watermark);
    assert_eq!(fs::read(&path).unwrap(), oversized);
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));

    project.journal = project.journal.with_bounds(ResourceBounds::default());
    assert_pending_mutations_refused(&project, pending, watermark);
    assert_eq!(project.journal.entry(pending).unwrap(), Some(entry.clone()));
    assert_eq!(fs::read(&path).unwrap(), oversized);
    project.journal = project.journal.with_bounds(bounds);

    let mut project = project.reopened();
    let error = project.recover().unwrap_err();
    assert_physical_bound(&error, &path, limit);
    assert_eq!(project.journal.materialized_through().unwrap(), watermark);
    assert_eq!(project.journal.entry(pending).unwrap(), Some(entry));
    assert_eq!(fs::read(&path).unwrap(), oversized);

    assert_eq!(expected.len() as u64, limit);
    replace_file(&path, expected).unwrap();
    assert_eq!(
        project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed")
            .replayed(),
        [pending]
    );
    assert_eq!(fs::read(&path).unwrap(), expected);
    assert_eq!(project.journal.materialized_through().unwrap(), pending);
    assert_eq!(
        project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed")
            .replayed(),
        []
    );
    project.journal = project.journal.with_bounds(ResourceBounds::default());
    assert_healthy_append_after_recovery(&project, pending);
    let project = project.reopened();
    assert_eq!(fs::read(&path).unwrap(), expected);
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        pending.next().unwrap()
    );
}

fn assert_pending_mutations_refused(project: &Project, pending: Sequence, watermark: Sequence) {
    let events = project.journal.subscribe();
    let claim = name_claim(0x2000, "healthy", SourceClass::HumanDecision);
    let file = EntityFile::builder()
        .element(claim.content().element())
        .claims([claim.clone()])
        .build()
        .unwrap();
    file.to_bytes_bounded(project.journal.bounds()).unwrap();
    let import = TreeImport::builder()
        .manifest(project.journal.manifest().unwrap())
        .entities(BTreeMap::from([(file.element(), file)]))
        .conflicts(BTreeMap::new())
        .rejected(Vec::new())
        .build();
    let next = watermark.next().unwrap();
    for refusal in [
        project.journal.append(&assert_request(&[claim])),
        project.journal.revert(pending, None, person()),
        project.journal.migrate_format(None, person()),
    ] {
        assert_blocked_by(&refusal, next);
    }
    // An import was read from a tree that lacks the entry, so it is refused without writing it.
    assert!(matches!(
        project.journal.import_external(&import, None, person()),
        Err(JournalError::NotMaterialized { sequence }) if sequence == next
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), pending);
    assert_eq!(project.journal.materialized_through().unwrap(), watermark);
    assert_eq!(
        project.journal.entity(element(0x2000)).unwrap(),
        EntityFile::empty(element(0x2000))
    );
    assert_eq!(project.read_file(0x2000), None);
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    match project.journal.plan_checkpoint() {
        Ok(Some(plan)) => assert!(plan.range().last() <= watermark),
        Err(JournalError::NotMaterialized { sequence }) => {
            assert_eq!(sequence, watermark.next().unwrap());
        }
        other => panic!("checkpoint must exclude pending history: {other:?}"),
    }
}

fn assert_healthy_append_after_recovery(project: &Project, pending: Sequence) {
    let events = project.journal.subscribe();
    let claim = name_claim(0x2000, "healthy", SourceClass::HumanDecision);
    let file = EntityFile::builder()
        .element(claim.content().element())
        .claims([claim.clone()])
        .build()
        .unwrap();
    let next = pending.next().unwrap();
    assert_eq!(
        project
            .journal
            .append(&assert_request(&[claim]))
            .unwrap()
            .continue_value()
            .expect("append completed")
            .sequence(),
        Some(next)
    );
    assert_eq!(project.journal.materialized_through().unwrap(), next);
    assert_eq!(project.read_file(0x2000), Some(file.to_bytes().unwrap()));
    assert_eq!(events.try_recv().unwrap().sequence(), next);
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    assert!(project.journal.plan_checkpoint().unwrap().is_some());
    assert_eq!(
        project
            .journal
            .migrate_format(None, person())
            .unwrap()
            .continue_value()
            .expect("format migration completed"),
        precision_journal::AppendOutcome::Unchanged
    );
}

#[test]
fn oversized_entity_bytes_preserve_the_pending_append_and_recover_after_restoration() {
    let claim = name_claim(0x1000, "pending", SourceClass::HumanDecision);
    let expected = EntityFile::builder()
        .element(claim.content().element())
        .claims([claim.clone()])
        .build()
        .unwrap();
    assert_pending_file_admission(
        Project::new(),
        &assert_request(&[claim]),
        ProjectFile::Entity(expected.path()),
        &expected.to_bytes().unwrap(),
    );
}

#[test]
fn oversized_review_bytes_preserve_the_pending_review_and_recover_after_restoration() {
    let project = conflicting_names(ResourceBounds::default());
    let review = current_review(&project);
    let acknowledgement = ConflictAcknowledgement::builder()
        .conflict(review.conflict().clone())
        .policy(review.policy().clone())
        .claims(
            project
                .journal
                .entity(element(0x1000))
                .unwrap()
                .claims()
                .to_vec(),
        )
        .reviewed_by(person())
        .build()
        .unwrap();
    let expected = ConflictFile::new(review.conflict().id(), [acknowledgement]).unwrap();
    assert_pending_file_admission(
        project,
        &review_append(&review, person()),
        ProjectFile::Conflict(expected.path()),
        &expected.to_bytes().unwrap(),
    );
}

#[test]
fn oversized_manifest_bytes_preserve_the_pending_edit_and_recover_after_restoration() {
    let expected = ProjectManifest::builder().inputs(vec![input()]).build();
    assert_pending_file_admission(
        Project::new(),
        &manifest_request(person(), vec![ManifestEdit::add_input(input())]),
        ProjectFile::Manifest,
        &expected.to_bytes().unwrap(),
    );
}

#[test]
fn exact_physical_entity_bytes_are_admitted_before_comparison() {
    let claim = name_claim(0x1000, "present", SourceClass::HumanDecision);
    let expected = EntityFile::builder()
        .element(claim.content().element())
        .claims([claim.clone()])
        .build()
        .unwrap();
    let bytes = expected.to_bytes().unwrap();
    let project = Project::with_bounds(
        ResourceBounds::builder()
            .project_file_size_bytes(bytes.len() as u64)
            .build(),
    );
    replace_file(&project.file_of(0x1000), &bytes).unwrap();
    project
        .journal
        .append(&assert_request(&[claim]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(project.read_file(0x1000), Some(bytes));
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(1)
    );
}

#[test]
fn an_unreadable_physical_file_retains_its_path_and_operating_system_cause() {
    let project = Project::new();
    let path = project.file_of(0x1000);
    fs::create_dir_all(&path).unwrap();
    let claim = name_claim(0x1000, "pending", SourceClass::HumanDecision);
    let error = project
        .journal
        .append(&assert_request(&[claim]))
        .unwrap_err();
    let cause = unwritten(&error, Sequence::new(1));
    assert!(
        matches!(cause, JournalError::PhysicalFileRead { path: found, source: ReadError::Io(_) } if found == &path)
    );
    let read = cause.source().unwrap().downcast_ref::<ReadError>().unwrap();
    assert!(
        read.source()
            .unwrap()
            .downcast_ref::<std::io::Error>()
            .is_some()
    );
    assert!(path.is_dir());
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::NONE
    );
    let pending = Sequence::new(1);
    let entry = project.journal.entry(pending).unwrap().unwrap();
    assert_pending_mutations_refused(&project, pending, Sequence::NONE);
    assert!(path.is_dir());
    assert_eq!(project.journal.entry(pending).unwrap(), Some(entry));
    fs::remove_dir(&path).unwrap();
    assert_eq!(
        project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed")
            .replayed(),
        [pending]
    );
    assert_healthy_append_after_recovery(&project, pending);
    let project = project.reopened();
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(2)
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

#[cfg(windows)]
#[test]
fn a_replacement_sharing_failure_preserves_pending_history_until_recovery() {
    use self::constants::FILE_SHARE_READ;
    use std::os::windows::fs::OpenOptionsExt;
    let project = Project::new();
    let path = project.file_of(0x1000);
    let claim = name_claim(0x1000, "pending", SourceClass::HumanDecision);
    let before = EntityFile::empty(claim.content().element())
        .to_bytes()
        .unwrap();
    replace_file(&path, &before).unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .unwrap();
    let events = project.journal.subscribe();
    let error = project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap_err();
    let pending = Sequence::new(1);
    let cause = unwritten(&error, pending);
    let JournalError::Materialization {
        sequence,
        path: found,
        source,
    } = cause
    else {
        panic!("replacement refusal required: {cause:?}");
    };
    assert_eq!(*sequence, pending);
    assert_eq!(found, &path);
    let Some(FileChangeRefusal::HeldOpen {
        path: holder_of,
        source: native,
    }) = FileChangeRefusal::carried_by(source)
    else {
        panic!("a refusal naming the held file is required: {source:?}");
    };
    assert_eq!(holder_of.file_name(), path.file_name());
    assert!(native.raw_os_error().is_some());
    assert!(cause.source().unwrap().is::<std::io::Error>());
    let entry = project.journal.entry(pending).unwrap().unwrap();
    assert_pending_mutations_refused(&project, pending, Sequence::NONE);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(project.journal.entry(pending).unwrap(), Some(entry));
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    drop(held);
    let expected = EntityFile::builder()
        .element(claim.content().element())
        .claims([claim])
        .build()
        .unwrap();
    assert_eq!(
        project
            .recover()
            .unwrap()
            .continue_value()
            .expect("recovery completed")
            .replayed(),
        [pending]
    );
    assert_eq!(fs::read(&path).unwrap(), expected.to_bytes().unwrap());
    assert_healthy_append_after_recovery(&project, pending);
    let project = project.reopened();
    assert_eq!(
        project.journal.materialized_through().unwrap(),
        Sequence::new(2)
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
