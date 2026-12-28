use precision_journal::{JournalError, Sequence, constants::EVIDENCE_TABLE};
use precision_project_format::{EvidenceFileError, ProjectFile, StoredEvidence, encode_evidence};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreWriter};

use super::{Project, import_chunks, import_files, record};

#[test]
fn the_current_file_limit_applies_to_the_largest_retained_chunk() {
    let project = Project::new();
    let (_, encoded) = import_chunks(&project);
    let at = project.journal.last_sequence().unwrap();
    let largest = encoded
        .chunks()
        .iter()
        .max_by_key(|file| file.bytes().len())
        .unwrap();
    let size = largest.bytes().len() as u64;
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::ProjectFileSize, size);
    let journal = project.journal.with_bounds(bounds);
    let tree = journal.tree_through(at).unwrap();
    assert_eq!(
        tree[&ProjectFile::Evidence(largest.path())],
        largest.bytes()
    );
    bounds.set_limit(ResourceBound::ProjectFileSize, size - 1);
    let journal = journal.with_bounds(bounds);
    assert!(matches!(
        journal.tree_through(at),
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize,
                ..
            }
        ))
    ));
}

#[test]
fn a_checkpoint_admits_the_sum_of_the_files_it_keeps() {
    let project = Project::new();
    let mut bounds = ResourceBounds::default();
    for batch in 0..8 {
        let records = (0..32)
            .map(|offset| record(batch * 32 + offset))
            .collect::<Vec<_>>();
        let encoded = encode_evidence(&records, &bounds).unwrap();
        import_files(&project, &encoded, &bounds);
    }
    let at = project.journal.last_sequence().unwrap();
    let tree = project.journal.tree_through(at).unwrap();
    let total = tree.values().map(|bytes| bytes.len() as u64).sum::<u64>();
    bounds.set_limit(ResourceBound::PassMemory, total);
    let journal = project.journal.with_bounds(bounds);
    assert_eq!(journal.tree_through(at).unwrap(), tree);
    bounds.set_limit(ResourceBound::PassMemory, total - 1);
    let journal = journal.with_bounds(bounds);
    // Each source entry still fits the same policy on its own.
    for number in 1..=at.get() {
        assert!(journal.entry(Sequence::new(number)).unwrap().is_some());
    }
    assert!(matches!(
        journal.tree_through(at),
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            }
        ))
    ));
}

#[test]
fn a_missing_recorded_chunk_refuses_the_tree_even_when_the_disk_copy_survives() {
    let project = Project::new();
    let (_, encoded) = import_chunks(&project);
    let removed = encoded.chunks().first().unwrap();
    let at = project.journal.last_sequence().unwrap();
    let (project, ()) = project.read_closed(|store| {
        let mut writer = store.write().unwrap();
        writer
            .delete(
                EVIDENCE_TABLE,
                removed.address().identity().to_string().as_bytes(),
            )
            .unwrap();
        writer.commit().unwrap();
    });
    assert!(
        project
            .root()
            .join(removed.path().relative_path())
            .is_file()
    );
    assert!(matches!(
        project.journal.tree_through(at),
        Err(JournalError::EvidenceFile(EvidenceFileError::Missing { address }))
            if address == removed.address()
    ));
}

#[test]
fn even_a_correctly_named_orphan_cannot_enter_the_initial_tree() {
    let file = StoredEvidence::of_bytes(b"unrecorded".to_vec());
    let (project, ()) = Project::new().read_closed(|store| {
        let mut writer = store.write().unwrap();
        writer
            .put(
                EVIDENCE_TABLE,
                file.address().identity().to_string().as_bytes(),
                file.bytes(),
            )
            .unwrap();
        writer.commit().unwrap();
    });
    assert!(matches!(
        project.journal.tree_through(Sequence::NONE),
        Err(JournalError::UnrecordedEvidence { address }) if address == file.address()
    ));
}
