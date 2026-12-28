//! Canonical write admission preserves the configured readability of durable state.

use precision_claims::{Claim, SourceClass};
use precision_journal::{AppendOutcome, JournalError, ManifestEdit};
use precision_project_format::{EntityFile, EntityFileError, ManifestError, ProjectManifest};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{Project, assert_request, input, manifest_request, name_claim, person};

fn canonical_bytes(claims: &[Claim]) -> Vec<u8> {
    EntityFile::builder()
        .element(claims[0].content().element())
        .claims(claims.to_vec())
        .build()
        .unwrap()
        .to_bytes()
        .unwrap()
}

#[test]
fn cumulative_retained_claims_cannot_exceed_the_readable_record_count() {
    let project = Project::with_bounds(ResourceBounds::builder().project_record_count(1).build());
    let first = name_claim(1, "first", SourceClass::HumanDecision);
    let second = name_claim(1, "second", SourceClass::HumanDecision);
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&first)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let sequence = project.journal.last_sequence().unwrap();
    let bytes = std::fs::read(project.file_of(1)).unwrap();
    let error = project
        .journal
        .append(&assert_request(std::slice::from_ref(&second)))
        .unwrap_err();
    assert!(matches!(
        error,
        JournalError::EntityFile(EntityFileError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordCount,
            limit: 1,
            attempted: 2
        }))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), sequence);
    assert_eq!(std::fs::read(project.file_of(1)).unwrap(), bytes);
    assert_eq!(
        project
            .journal
            .entity(first.content().element())
            .unwrap()
            .claims(),
        std::slice::from_ref(&first)
    );
    assert_eq!(
        project
            .journal
            .append(&assert_request(std::slice::from_ref(&first)))
            .unwrap(),
        std::ops::ControlFlow::Continue(AppendOutcome::Unchanged)
    );
    let project = project.reopened();
    assert_eq!(
        project
            .journal
            .entity(first.content().element())
            .unwrap()
            .claims(),
        std::slice::from_ref(&first)
    );
    let project =
        project.reopened_with_bounds(ResourceBounds::builder().project_record_count(2).build());
    project
        .journal
        .append(&assert_request(&[second]))
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert_eq!(
        project
            .journal
            .entity(first.content().element())
            .unwrap()
            .claims()
            .len(),
        2
    );
}

#[test]
fn exact_record_and_file_budgets_include_their_declared_boundaries() {
    let claim = name_claim(1, &"n".repeat(2048), SourceClass::HumanDecision);
    let bytes = canonical_bytes(std::slice::from_ref(&claim));
    let file_size = u64::try_from(bytes.len()).unwrap();
    let record_size = file_size - 1;
    for accepted in [true, false] {
        let reduction = u64::from(!accepted);
        for (bound, size, bounds) in [
            (
                ResourceBound::ProjectRecordSize,
                record_size,
                ResourceBounds::builder()
                    .project_record_size_bytes(record_size - reduction)
                    .build(),
            ),
            (
                ResourceBound::ProjectFileSize,
                file_size,
                ResourceBounds::builder()
                    .project_file_size_bytes(file_size - reduction)
                    .build(),
            ),
        ] {
            let limit = size - reduction;
            let project = Project::with_bounds(bounds);
            let before = project.journal.last_sequence().unwrap();
            let result = project
                .journal
                .append(&assert_request(std::slice::from_ref(&claim)));
            if accepted {
                result.unwrap().continue_value().expect("append completed");
                assert_eq!(std::fs::read(project.file_of(1)).unwrap(), bytes);
                let project = project.reopened();
                assert_eq!(
                    project
                        .journal
                        .entity(claim.content().element())
                        .unwrap()
                        .claims(),
                    std::slice::from_ref(&claim)
                );
            } else {
                let JournalError::EntityFile(EntityFileError::Bound(
                    ResourceBoundError::LimitReached {
                        bound: actual,
                        limit: actual_limit,
                        attempted,
                    },
                )) = result.unwrap_err()
                else {
                    panic!("canonical write admission keeps its exact typed budget");
                };
                assert_eq!((actual, actual_limit, attempted), (bound, limit, size));
                assert_eq!(project.journal.last_sequence().unwrap(), before);
                assert!(!project.file_of(1).exists());
            }
        }
    }
}

#[test]
fn a_large_later_entity_rolls_back_every_write_and_a_smaller_edit_still_works() {
    let small = name_claim(1, "small", SourceClass::HumanDecision);
    let large = name_claim(2, &"l".repeat(2048), SourceClass::HumanDecision);
    let maximum = u64::try_from(canonical_bytes(std::slice::from_ref(&small)).len() - 1).unwrap();
    let project = Project::with_bounds(
        ResourceBounds::builder()
            .project_record_size_bytes(maximum)
            .build(),
    );
    let sequence = project.journal.last_sequence().unwrap();
    assert!(matches!(
        project
            .journal
            .append(&assert_request(&[small.clone(), large.clone()])),
        Err(JournalError::EntityFile(EntityFileError::Bound(_)))
    ));
    assert_eq!(project.journal.last_sequence().unwrap(), sequence);
    for claim in [small.clone(), large] {
        assert_eq!(
            project
                .journal
                .entity(claim.content().element())
                .unwrap()
                .claims(),
            []
        );
    }
    assert!(!project.file_of(1).exists());
    assert!(!project.file_of(2).exists());
    project
        .journal
        .append(&assert_request(std::slice::from_ref(&small)))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let project = project.reopened();
    assert_eq!(
        project
            .journal
            .entity(small.content().element())
            .unwrap()
            .claims(),
        &[small]
    );
}

#[test]
fn manifest_growth_obeys_exact_file_budget_before_durable_commit() {
    let expected = ProjectManifest::builder().inputs(vec![input()]).build();
    let bytes = expected.to_bytes().unwrap();
    let size = u64::try_from(bytes.len()).unwrap();
    for (limit, accepted) in [(size - 1, false), (size, true)] {
        let project = Project::with_bounds(
            ResourceBounds::builder()
                .project_file_size_bytes(limit)
                .build(),
        );
        let before = project.journal.manifest().unwrap();
        let sequence = project.journal.last_sequence().unwrap();
        let result = project.journal.append(&manifest_request(
            person(),
            vec![ManifestEdit::add_input(input())],
        ));
        if accepted {
            result.unwrap().continue_value().expect("append completed");
            assert_eq!(project.journal.manifest().unwrap(), expected);
            let project = project.reopened();
            assert_eq!(project.journal.manifest().unwrap(), expected);
        } else {
            assert!(matches!(
                result,
                Err(JournalError::ManifestRefused(ManifestError::Bound(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::ProjectFileSize,
                        ..
                    }
                )))
            ));
            assert_eq!(project.journal.last_sequence().unwrap(), sequence);
            assert_eq!(project.journal.manifest().unwrap(), before);
            assert_eq!(
                std::fs::read(
                    project
                        .root()
                        .join(precision_project_format::ProjectFile::manifest_path())
                )
                .unwrap(),
                before.to_bytes().unwrap()
            );
        }
    }
}
