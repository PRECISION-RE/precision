use std::error::Error;

use precision_claims::{Claim, ClaimContent, ClaimError, FactKey, FactKind, SourceClass};
use precision_journal::{
    ClaimEdit, EntityChange, EntityEdit, JournalEntry, JournalError, OperationKind, Sequence,
};
use precision_project_format::{EntityFile, EntityFileError, decode_record, encode_record};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{Project, assert_request, element, name_claim, person, request};

fn dependent_claim(count: u64) -> Claim {
    let policy = ResourceBounds::builder().entry_count(count).build();
    let template = name_claim(1, "dependent", SourceClass::HumanDecision);
    let content = template.content();
    Claim::new(
        ClaimContent::builder()
            .bounds(&policy)
            .element(content.element())
            .value(content.value().clone())
            .source(content.source())
            .producer(content.producer().clone())
            .attribution(content.attribution().clone())
            .evidence(content.evidence())
            .dependencies(
                (0..count)
                    .map(|address| {
                        FactKey::builder()
                            .element(element(address))
                            .kind(FactKind::Name)
                            .build()
                    })
                    .collect(),
            )
            .build()
            .unwrap(),
    )
}

#[test]
fn public_append_admits_exact_configured_slots_without_partial_publication() {
    for limit in [0, 1, 257, 300] {
        let project = Project::with_bounds(ResourceBounds::builder().entry_count(limit).build());
        let exact = dependent_claim(limit);
        project
            .journal
            .append(&assert_request(std::slice::from_ref(&exact)))
            .unwrap()
            .continue_value()
            .expect("append completed");
        let before = project.journal.last_sequence().unwrap();
        let bytes = project.read_file(1).unwrap();
        let refused = dependent_claim(limit + 1);
        let error = project
            .journal
            .append(&assert_request(std::slice::from_ref(&refused)))
            .unwrap_err();
        assert!(
            matches!(error, JournalError::ClaimAdmission { claim, .. } if claim == refused.id())
        );
        let source = error
            .source()
            .unwrap()
            .downcast_ref::<ClaimError>()
            .unwrap();
        assert!(
            matches!(source, ClaimError::TooManyDependencies { count, max, .. }
            if *count == limit + 1 && *max == limit)
        );
        assert_eq!(
            source
                .source()
                .unwrap()
                .downcast_ref::<ResourceBoundError>(),
            Some(&ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                limit,
                attempted: limit + 1,
            })
        );
        assert_eq!(project.journal.last_sequence().unwrap(), before);
        assert_eq!(project.read_file(1).unwrap(), bytes);
        assert_eq!(
            project.journal.entity(element(1)).unwrap().claims(),
            [exact]
        );
    }
}

#[test]
fn stored_queries_and_restart_use_the_same_liftable_dependency_policy() {
    let claim = dependent_claim(300);
    let canonical = encode_record(&claim).unwrap();
    assert_eq!(decode_record::<Claim>(&canonical).unwrap(), claim);
    let lifted = ResourceBounds::builder().entry_count(300).build();
    let project = Project::with_bounds(lifted);
    let sequence = project
        .journal
        .append(&assert_request(std::slice::from_ref(&claim)))
        .unwrap()
        .continue_value()
        .expect("append completed")
        .sequence()
        .unwrap();
    let entry = project.journal.entry(sequence).unwrap().unwrap();
    let bytes = project.read_file(1).unwrap();
    let project = project.reopened_with_bounds(ResourceBounds::builder().entry_count(257).build());
    assert!(matches!(
        project.journal.entity(element(1)),
        Err(JournalError::CorruptIndex {
            source,
            ..
        }) if matches!(source.as_ref(), EntityFileError::Claim { .. })
    ));
    assert!(matches!(
        project.journal.entry(sequence),
        Err(JournalError::ClaimAdmission { .. })
    ));
    assert!(matches!(
        project.journal.entries_from(Sequence::new(1), 1),
        Err(JournalError::ClaimAdmission { .. })
    ));
    assert!(matches!(
        project.journal.revert(sequence, None, person()),
        Err(JournalError::ClaimAdmission { .. })
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), sequence);
    assert_eq!(project.read_file(1).unwrap(), bytes);

    let project = project.reopened_with_bounds(lifted);
    assert_eq!(project.journal.entry(sequence).unwrap().unwrap(), entry);
    assert_eq!(
        project.journal.entity(element(1)).unwrap().claims(),
        std::slice::from_ref(&claim)
    );
    assert_eq!(
        encode_record(&project.journal.entity(element(1)).unwrap().claims()[0]).unwrap(),
        canonical
    );
    let undo = project
        .journal
        .revert(sequence, None, person())
        .unwrap()
        .continue_value()
        .expect("revert completed")
        .sequence()
        .unwrap();
    assert!(project.journal.entity(element(1)).unwrap().is_empty());
    assert!(
        project
            .journal
            .revert(undo, None, person())
            .unwrap()
            .is_continue()
    );
    let project = project.reopened();
    assert_eq!(
        project.journal.entity(element(1)).unwrap().claims(),
        [claim]
    );
}

#[test]
fn individual_file_limits_and_aggregate_history_memory_are_independent() {
    let before = [1, 2].map(|address| name_claim(address, "before", SourceClass::HumanDecision));
    let after = [1, 2].map(|address| name_claim(address, "afterx", SourceClass::HumanDecision));
    let replacement = replace_each_claim(&before, &after);

    let sequence = Sequence::new(2);
    let expected = expected_replacement_history(sequence, &before, &after);
    let history_bytes = encode_record(&expected).unwrap();
    let (file_bytes, smallest_before) = checked_history_file_bounds(&expected);
    assert!(history_bytes.len() as u64 > file_bytes);
    let exact = ResourceBounds::builder()
        .project_file_size_bytes(file_bytes)
        .pass_memory_bytes(history_bytes.len() as u64)
        .build();
    let project = project_with_claims(exact, &before);
    project
        .journal
        .append(&replacement)
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(project.journal.entry(sequence).unwrap().unwrap(), expected);
    let project = project.reopened();
    assert_eq!(
        encode_record(&project.journal.entry(sequence).unwrap().unwrap()).unwrap(),
        history_bytes
    );

    let too_small_file = ResourceBounds::builder()
        .project_file_size_bytes(smallest_before - 1)
        .pass_memory_bytes(history_bytes.len() as u64)
        .build();
    let project = Project::with_bounds(too_small_file);
    assert!(matches!(
        project.journal.append(&assert_request(&before)),
        Err(JournalError::EntityFile(_))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::NONE);
    assert_eq!(project.journal.entities().unwrap(), [] as [EntityFile; 0]);
    assert_eq!(project.read_file(1), None);
    assert_eq!(project.read_file(2), None);

    let too_small_postimage = ResourceBounds::builder()
        .project_file_size_bytes(file_bytes - 1)
        .pass_memory_bytes(history_bytes.len() as u64)
        .build();
    let project = project_with_claims(too_small_postimage, &before);
    let old_files = [project.read_file(1), project.read_file(2)];
    assert!(matches!(
        project.journal.append(&replacement),
        Err(JournalError::EntityFile(EntityFileError::Bound(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::ProjectFileSize,
                ..
            }
        )))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
    assert_eq!([project.read_file(1), project.read_file(2)], old_files);
    let project = project.reopened_with_bounds(exact);
    project
        .journal
        .append(&replacement)
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(project.journal.entry(sequence).unwrap().unwrap(), expected);

    let too_small_row = ResourceBounds::builder()
        .project_file_size_bytes(file_bytes)
        .pass_memory_bytes(history_bytes.len() as u64 - 1)
        .build();
    let project = project_with_claims(too_small_row, &before);
    let old_files = [project.read_file(1), project.read_file(2)];
    let error = project.journal.append(&replacement).unwrap_err();
    assert!(
        matches!(error, JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory, limit, attempted,
    }) if limit == history_bytes.len() as u64 - 1 && attempted == history_bytes.len() as u64)
    );
    assert_eq!(project.journal.last_sequence().unwrap(), Sequence::new(1));
    assert_eq!([project.read_file(1), project.read_file(2)], old_files);
    let project = project.reopened_with_bounds(exact);
    project
        .journal
        .append(&replacement)
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(project.journal.entry(sequence).unwrap().unwrap(), expected);
    assert_eq!(
        encode_record(&project.journal.entry(sequence).unwrap().unwrap()).unwrap(),
        history_bytes
    );
}

fn replace_each_claim(before: &[Claim], after: &[Claim]) -> precision_journal::AppendRequest {
    request(
        person(),
        before
            .iter()
            .zip(after)
            .map(|(before, after)| {
                EntityEdit::new(
                    before.content().element(),
                    vec![
                        ClaimEdit::retract(before.id()),
                        ClaimEdit::assert(after.clone()),
                    ],
                )
            })
            .collect(),
    )
}

fn project_with_claims(bounds: ResourceBounds, before: &[Claim]) -> Project {
    let project = Project::with_bounds(bounds);
    project
        .journal
        .append(&assert_request(before))
        .unwrap()
        .continue_value()
        .expect("append completed");
    project
}

fn expected_replacement_history(
    sequence: Sequence,
    before: &[Claim],
    after: &[Claim],
) -> JournalEntry {
    JournalEntry::builder()
        .sequence(sequence)
        .attribution(person())
        .operation(OperationKind::Edit)
        .changes(
            before
                .iter()
                .zip(after)
                .map(|(before, after)| {
                    let mut retained = vec![before.clone().retracted(), after.clone()];
                    retained.sort_by_key(Claim::id);
                    EntityChange::builder()
                        .element(before.content().element())
                        .before(vec![before.clone()])
                        .after(retained)
                        .build()
                })
                .collect(),
        )
        .build()
}

fn checked_history_file_bounds(expected: &JournalEntry) -> (u64, u64) {
    let mut file_bytes = 0;
    let mut smallest_before = u64::MAX;
    for change in expected.changes() {
        let before_file = change.before_file().unwrap();
        let after_file = change.after_file().unwrap();
        let before_bytes = before_file.to_bytes().unwrap();
        let after_bytes = after_file.to_bytes().unwrap();
        assert_eq!(before_file.claims().len(), 1);
        assert_eq!(after_file.claims().len(), 2);
        assert!(after_bytes.len() > before_bytes.len());
        smallest_before = smallest_before.min(before_bytes.len() as u64);
        file_bytes = file_bytes.max(after_bytes.len() as u64);
        for (file, bytes) in [(before_file, before_bytes), (after_file, after_bytes)] {
            let length = bytes.len() as u64;
            let exact_file = ResourceBounds::builder()
                .project_file_size_bytes(length)
                .build();
            assert_eq!(file.to_bytes_bounded(&exact_file).unwrap(), bytes);
            let short_file = ResourceBounds::builder()
                .project_file_size_bytes(length - 1)
                .build();
            assert!(matches!(
                file.to_bytes_bounded(&short_file),
                Err(EntityFileError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::ProjectFileSize,
                    limit,
                    attempted,
                })) if limit == length - 1 && attempted == length
            ));
        }
    }
    (file_bytes, smallest_before)
}
