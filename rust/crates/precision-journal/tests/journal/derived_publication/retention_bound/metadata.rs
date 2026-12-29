//! An observed page binds the limit in force, even between a restart and the next write.

use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_journal::{
    AnalysisRevision, DerivedError, JournalError, NamespaceMetadataPageRequest, NamespaceSource,
    RetentionLimit,
};
use precision_resource_bounds::{ResourceBound, ResourceBounds, ScopedMemory};

use super::{append_a_claim, held_by_entry_count, lowered, selected_and_published, state};
use crate::common::Project;

fn held_project() -> (Project, NamespaceId, u64) {
    let (project, namespace) = selected_and_published();
    let bounds = lowered(&project, namespace);
    let limit = bounds.limit(ResourceBound::EntryCount);
    let project = project.reopened_with_bounds(bounds);
    append_a_claim(&project, 1);
    assert_eq!(state(&project, namespace), held_by_entry_count());
    (project, namespace, limit)
}

fn metadata(
    project: &Project,
    namespace: NamespaceId,
    expected_limit: u64,
    binding: Option<InputIdentity>,
) -> Result<(InputIdentity, AnalysisRevision), JournalError> {
    let request = NamespaceMetadataPageRequest::builder()
        .source(NamespaceSource::Observed)
        .maybe_binding(binding)
        .limit(1)
        .build();
    let bounds = project.journal.bounds();
    let memory = ScopedMemory::new(bounds);
    let checkpoint = || Ok(());
    let result =
        project
            .journal
            .with_namespace_metadata_page(&request, &memory, &checkpoint, |page| {
                let mut observed = None;
                let visited = page.visit(&checkpoint, |source| {
                    assert_eq!(source.namespace(), namespace);
                    let hold =
                        source.retention_hold(RetentionLimit::EntryCount, bounds, &checkpoint)?;
                    let hold = hold.continue_value().expect("the retention read completes");
                    assert!(observed.replace(hold.limit_value).is_none());
                    Ok::<_, JournalError>(ControlFlow::Continue(ControlFlow::<()>::Continue(())))
                })?;
                assert!(
                    visited
                        .continue_value()
                        .expect("the visit completes")?
                        .is_continue()
                );
                assert_eq!(observed, Some(expected_limit));
                Ok::<_, JournalError>(ControlFlow::Continue((page.binding(), page.revision())))
            })?;
    result
        .continue_value()
        .expect("the metadata page completes")
}

#[test]
fn metadata_continuation_tracks_exposed_retention_limit_when_the_view_is_unchanged() {
    let (project, namespace, limit) = held_project();
    assert!(limit > 2);
    let (binding, revision) = metadata(&project, namespace, limit, None).unwrap();
    let lowered = limit - 1;
    let project =
        project.reopened_with_bounds(ResourceBounds::builder().entry_count(lowered).build());
    assert_eq!(state(&project, namespace), held_by_entry_count());
    let (_, next_revision) = metadata(&project, namespace, lowered, None).unwrap();
    assert_eq!(
        revision, next_revision,
        "the test isolates the exposed retention figure from the view identity"
    );
    assert!(matches!(
        metadata(&project, namespace, lowered, Some(binding)),
        Err(JournalError::Derived(DerivedError::StaleCursor))
    ));
}

#[test]
fn a_held_namespace_remains_pageable_when_the_entry_limit_grows_beyond_safe_json_integers() {
    let (mut project, namespace, _) = held_project();
    let largest_safe = u64::try_from(precision_decimal_integer::MAX_SAFE_JSON_INTEGER).unwrap();
    let mut previous = None;
    for limit in [largest_safe, largest_safe + 1, largest_safe + 2, u64::MAX] {
        project =
            project.reopened_with_bounds(ResourceBounds::builder().entry_count(limit).build());
        let current = metadata(&project, namespace, limit, None).unwrap();
        assert_eq!(
            metadata(&project, namespace, limit, Some(current.0)).unwrap(),
            current
        );
        if let Some((binding, revision)) = previous {
            assert_eq!(current.1, revision, "only the exposed limit changes");
            assert!(matches!(
                metadata(&project, namespace, limit, Some(binding)),
                Err(JournalError::Derived(DerivedError::StaleCursor))
            ));
        }
        previous = Some(current);
    }
}
