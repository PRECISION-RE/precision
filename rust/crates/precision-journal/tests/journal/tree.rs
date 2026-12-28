//! The tree of the project as the entries up to a sequence number leave it, which a checkpoint commits.

use precision_claims::SourceClass;
use precision_journal::{JournalError, ManifestEdit, Sequence, constants::JOURNAL_TABLE};
use precision_project_format::{EntityPath, ProjectFile, ProjectManifest};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};

use crate::common::{
    Project, assert_request, element, input, manifest_request, name_claim, person,
};

fn entity(address: u64) -> ProjectFile {
    ProjectFile::Entity(EntityPath::for_element(element(address)))
}

#[test]
fn the_tree_through_the_last_entry_is_every_file_the_journal_holds() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[
            name_claim(0x1000, "a", SourceClass::HumanDecision),
            name_claim(0x2000, "b", SourceClass::HumanDecision),
        ]))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let tree = project.journal.tree_through(Sequence::new(1)).unwrap();

    let files: Vec<ProjectFile> = tree.keys().copied().collect();
    assert_eq!(
        files,
        [ProjectFile::Manifest, entity(0x1000), entity(0x2000)]
    );
    assert_eq!(
        tree.get(&entity(0x1000)),
        Some(&project.read_file(0x1000).unwrap())
    );
    assert_eq!(
        tree.get(&ProjectFile::Manifest),
        Some(&ProjectManifest::builder().build().to_bytes().unwrap())
    );
}

#[test]
fn the_tree_through_an_earlier_entry_leaves_out_what_the_later_entries_added() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "a",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let after_first = project.read_file(0x1000).unwrap();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x2000,
            "b",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let tree = project.journal.tree_through(Sequence::new(1)).unwrap();

    assert_eq!(tree.get(&entity(0x1000)), Some(&after_first));
    assert_eq!(tree.get(&entity(0x2000)), None);
}

#[test]
fn the_tree_through_an_earlier_entry_holds_the_files_a_later_entry_changed_as_they_were() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "first",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let after_first = project.read_file(0x1000).unwrap();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "second",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let after_second = project.read_file(0x1000).unwrap();
    assert_ne!(after_second, after_first);
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "third",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_ne!(project.read_file(0x1000).unwrap(), after_second);
    let second = project.journal.tree_through(Sequence::new(2)).unwrap();
    assert_eq!(second.get(&entity(0x1000)), Some(&after_second));

    let tree = project.journal.tree_through(Sequence::new(1)).unwrap();

    assert_eq!(tree.get(&entity(0x1000)), Some(&after_first));
}

#[test]
fn the_tree_through_an_earlier_entry_holds_a_file_a_later_undo_removed() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "a",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let after_first = project.read_file(0x1000).unwrap();
    project
        .journal
        .revert(Sequence::new(1), None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed");
    assert!(project.read_file(0x1000).is_none());

    let tree = project.journal.tree_through(Sequence::new(1)).unwrap();

    assert_eq!(tree.get(&entity(0x1000)), Some(&after_first));
    assert_eq!(
        project
            .journal
            .tree_through(Sequence::new(2))
            .unwrap()
            .get(&entity(0x1000)),
        None
    );
}

#[test]
fn the_tree_through_an_earlier_entry_holds_the_manifest_as_it_was() {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "a",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
        .journal
        .append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let tree = project.journal.tree_through(Sequence::new(1)).unwrap();

    assert_eq!(
        tree.get(&ProjectFile::Manifest),
        Some(&ProjectManifest::builder().build().to_bytes().unwrap())
    );
    let current = project.journal.tree_through(Sequence::new(2)).unwrap();
    assert_eq!(
        current.get(&ProjectFile::Manifest),
        Some(
            &ProjectManifest::builder()
                .inputs(vec![input()])
                .build()
                .to_bytes()
                .unwrap()
        )
    );
}

fn require_memory_refusal(error: &JournalError) {
    assert!(
        matches!(
            error,
            JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            })
        ),
        "{error:?}"
    );
}

#[test]
fn historical_files_and_excluded_paths_share_one_budget_without_duplicating_the_tip() {
    const COUNT: u64 = 12;
    let project = Project::new();
    let append = |address| {
        project
            .journal
            .append(&assert_request(&[name_claim(
                address,
                "original",
                SourceClass::HumanDecision,
            )]))
            .unwrap()
            .continue_value()
            .expect("append completed");
    };
    for index in 0..COUNT {
        append(0x1000 + index);
    }
    let cut = project.journal.last_sequence().unwrap();
    let expected = project.journal.tree_through(cut).unwrap();
    for number in 1..=COUNT {
        project
            .journal
            .revert(Sequence::new(number), None, person())
            .unwrap()
            .continue_value()
            .expect("revert completed");
    }
    for index in 0..COUNT {
        append(0x2000 + index);
    }
    let tip = project.journal.last_sequence().unwrap();
    let current = project.journal.tree_through(tip).unwrap();
    let bytes = |tree: &std::collections::BTreeMap<ProjectFile, Vec<u8>>| {
        tree.values().map(|bytes| bytes.len() as u64).sum::<u64>()
    };
    let peak = bytes(&expected) + COUNT * size_of::<ProjectFile>() as u64;
    assert!(bytes(&current) < peak);
    assert!(
        bytes(&expected) + bytes(&current) - current[&ProjectFile::Manifest].len() as u64 > peak
    );
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, peak);
    let journal = project.journal.with_bounds(bounds);
    assert_eq!(journal.tree_through(cut).unwrap(), expected);
    bounds.set_limit(ResourceBound::PassMemory, peak - 1);
    let journal = journal.with_bounds(bounds);
    assert_eq!(journal.tree_through(tip).unwrap(), current);
    require_memory_refusal(&journal.tree_through(cut).unwrap_err());

    // No single journal row explains the aggregate refusal.
    bounds.set_limit(ResourceBound::PassMemory, bytes(&expected) - 1);
    let journal = journal.with_bounds(bounds);
    for number in 1..=tip.get() {
        assert!(journal.entry(Sequence::new(number)).unwrap().is_some());
    }
    require_memory_refusal(&journal.tree_through(cut).unwrap_err());
}

#[test]
fn an_invalid_history_key_is_admitted_before_its_exact_diagnostic_is_copied() {
    for length in [1, 65_536] {
        let key = vec![255; length];
        let (project, ()) = Project::new().read_closed(|store| {
            let mut writer = store.write().unwrap();
            writer.put(JOURNAL_TABLE, &key, b"invalid").unwrap();
            writer.commit().unwrap();
        });
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, length as u64);
        let journal = project.journal.with_bounds(bounds);
        for error in [
            journal.last_sequence().unwrap_err(),
            journal.write_pending(None).unwrap_err(),
            journal.plan_checkpoint().unwrap_err(),
            journal.entries_from(Sequence::NONE, 1).unwrap_err(),
            journal.tree_through(Sequence::NONE).unwrap_err(),
        ] {
            assert!(
                matches!(error, JournalError::SequenceKeyEncoding { key: actual } if actual == key)
            );
        }
        bounds.set_limit(ResourceBound::PassMemory, length as u64 - 1);
        let journal = journal.with_bounds(bounds);
        require_memory_refusal(&journal.last_sequence().unwrap_err());
        require_memory_refusal(&journal.write_pending(None).unwrap_err());
        require_memory_refusal(&journal.plan_checkpoint().unwrap_err());
        require_memory_refusal(&journal.entries_from(Sequence::NONE, 1).unwrap_err());
        require_memory_refusal(&journal.tree_through(Sequence::NONE).unwrap_err());
    }
}

#[test]
fn the_manifest_must_match_its_last_recorded_image_even_for_an_earlier_cut() {
    use precision_journal::constants::{MANIFEST_KEY, MANIFEST_TABLE};

    for missing in [true, false] {
        let project = Project::new();
        project
            .journal
            .append(&manifest_request(
                person(),
                vec![ManifestEdit::add_input(input())],
            ))
            .unwrap()
            .continue_value()
            .unwrap();
        let initial = ProjectManifest::builder().build().to_bytes().unwrap();
        let (project, ()) = project.read_closed(|store| {
            let mut writer = store.write().unwrap();
            assert_ne!(
                writer.get(MANIFEST_TABLE, MANIFEST_KEY).unwrap().unwrap(),
                initial
            );
            if missing {
                writer.delete(MANIFEST_TABLE, MANIFEST_KEY).unwrap();
            } else {
                writer.put(MANIFEST_TABLE, MANIFEST_KEY, &initial).unwrap();
            }
            writer.commit().unwrap();
        });
        for through in [Sequence::NONE, Sequence::new(1)] {
            assert!(matches!(
                project.journal.tree_through(through),
                Err(JournalError::IndexImageMismatch {
                    file: ProjectFile::Manifest
                })
            ));
        }
    }
}

fn one_recorded_file() -> Project {
    let project = Project::new();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x1000,
            "original",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .unwrap();
    project
}

#[test]
fn missing_and_stale_entity_rows_cannot_replace_the_journal_image() {
    use precision_journal::constants::ENTITIES_TABLE;

    for missing in [true, false] {
        let project = one_recorded_file();
        let original = project.read_file(0x1000).unwrap();
        project
            .journal
            .append(&assert_request(&[name_claim(
                0x1000,
                "additional",
                SourceClass::HumanDecision,
            )]))
            .unwrap()
            .continue_value()
            .unwrap();
        let (project, ()) = project.read_closed(|store| {
            let mut writer = store.write().unwrap();
            let latest = writer.last(ENTITIES_TABLE).unwrap().unwrap();
            assert_ne!(latest.value(), original);
            if missing {
                writer.delete(ENTITIES_TABLE, latest.key()).unwrap();
            } else {
                writer.put(ENTITIES_TABLE, latest.key(), &original).unwrap();
            }
            writer.commit().unwrap();
        });
        for through in [Sequence::new(1), Sequence::new(2)] {
            assert!(matches!(project.journal.tree_through(through),
                Err(JournalError::IndexImageMismatch { file }) if file == entity(0x1000)));
        }
    }
}

#[test]
fn an_exact_key_diagnostic_shares_the_allowance_with_existing_checkpoint_state() {
    use precision_journal::constants::ENTITIES_TABLE;

    let key = vec![255; 65_536];
    for table in [JOURNAL_TABLE, ENTITIES_TABLE] {
        let project = one_recorded_file();
        let (project, ()) = project.read_closed(|store| {
            let mut writer = store.write().unwrap();
            writer.put(table, &key, b"unexpected").unwrap();
            writer.commit().unwrap();
        });
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, key.len() as u64);
        let journal = project.journal.with_bounds(bounds);
        require_memory_refusal(&journal.tree_through(Sequence::new(1)).unwrap_err());
        bounds.set_limit(ResourceBound::PassMemory, 2 * key.len() as u64);
        let journal = journal.with_bounds(bounds);
        assert!(matches!(
            journal.tree_through(Sequence::new(1)),
            Err(JournalError::SequenceKeyEncoding { key: actual } | JournalError::EntityKeyEncoding { key: actual })
                if actual == key
        ));
    }
}

#[test]
fn pending_checkpoints_and_watermarks_refuse_oversized_diagnostics_before_copying() {
    use precision_journal::constants::{CHECKPOINTS_TABLE, MATERIALIZED_KEY, STATE_TABLE};

    let malformed = vec![255; 65_536];
    let (project, ()) = Project::new().read_closed(|store| {
        let mut writer = store.write().unwrap();
        writer
            .put(CHECKPOINTS_TABLE, &malformed, b"unused")
            .unwrap();
        writer
            .put(STATE_TABLE, MATERIALIZED_KEY, &malformed)
            .unwrap();
        writer.commit().unwrap();
    });
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, malformed.len() as u64 - 1);
    let journal = project.journal.with_bounds(bounds);
    require_memory_refusal(&journal.pending_checkpoint().unwrap_err());
    require_memory_refusal(&journal.last_recorded_checkpoint().unwrap_err());
    require_memory_refusal(&journal.write_pending(None).unwrap_err());
    bounds.set_limit(
        ResourceBound::PassMemory,
        (malformed.len() + MATERIALIZED_KEY.len()) as u64,
    );
    let journal = journal.with_bounds(bounds);
    assert!(
        matches!(journal.pending_checkpoint(), Err(JournalError::CheckpointKeyEncoding { key }) if key == malformed)
    );
    assert!(
        matches!(journal.write_pending(None), Err(JournalError::WatermarkEncoding { key, value })
        if key == MATERIALIZED_KEY && value == malformed)
    );
}

#[test]
fn the_next_journal_page_stays_borrowed_until_its_budget_is_available() {
    let project = one_recorded_file();
    project
        .journal
        .append(&assert_request(&[name_claim(
            0x2000,
            "another",
            SourceClass::HumanDecision,
        )]))
        .unwrap()
        .continue_value()
        .unwrap();
    let (project, lengths) = project.read_closed(|store| {
        let reader = store.read().unwrap();
        [1, 2].map(|number| {
            reader
                .get(JOURNAL_TABLE, &Sequence::new(number).key())
                .unwrap()
                .unwrap()
                .len() as u64
        })
    });
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, lengths.iter().sum());
    let journal = project.journal.with_bounds(bounds);
    let entries = journal.entries_from(Sequence::new(1), 2).unwrap();
    assert_eq!(entries.len(), 2);

    bounds.set_limit(ResourceBound::PassMemory, lengths.iter().sum::<u64>() - 1);
    let journal = journal.with_bounds(bounds);
    assert_eq!(
        journal.entries_from(Sequence::NONE, 2).unwrap(),
        entries[..1]
    );
    assert_eq!(
        journal.entries_from(Sequence::new(2), 2).unwrap(),
        entries[1..]
    );
    assert_eq!(
        journal.entries_from(Sequence::new(1), 0).unwrap(),
        Vec::new()
    );
    let plan = journal.plan_checkpoint().unwrap().unwrap();
    assert_eq!(plan.range().first(), Sequence::new(1));
    assert_eq!(plan.range().last(), Sequence::new(2));

    bounds.set_limit(ResourceBound::PassMemory, lengths[0] - 1);
    let journal = journal.with_bounds(bounds);
    require_memory_refusal(&journal.entries_from(Sequence::new(1), 2).unwrap_err());
    assert_eq!(journal.last_sequence().unwrap(), Sequence::new(2));
}
