use std::cell::Cell;
use std::ops::ControlFlow;

use precision_journal::{
    DerivedError, JournalError, NamespaceMetadataPageRequest, NamespaceSource,
};
use precision_project_format::{EmissionMode, HashSink, emit_scoped};
use precision_resource_bounds::ScopedMemory;

use super::*;

/// Expects the retention holds of the confirmed page to state the rows and the memory of `observed`.
fn assert_confirmed_measures(
    journal: &Journal<RedbStore>,
    memory: &ScopedMemory<'_, ResourceBounds>,
    checkpoint: &impl Fn() -> Result<(), JournalError>,
    observed: &NamespaceSummary,
) {
    let bounds = ResourceBounds::default();
    let confirmed = NamespaceMetadataPageRequest::builder()
        .source(NamespaceSource::Confirmed)
        .limit(1)
        .build();
    let outcome = journal
        .with_namespace_metadata_page(&confirmed, memory, checkpoint, |page| {
            let visited = page.visit(checkpoint, |source| {
                let ControlFlow::Continue(entries) = source.retention_hold(
                    precision_journal::RetentionLimit::EntryCount,
                    &bounds,
                    checkpoint,
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let ControlFlow::Continue(bytes) = source.retention_hold(
                    precision_journal::RetentionLimit::PassMemory,
                    &bounds,
                    checkpoint,
                )?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                assert_eq!(entries.measure, observed.claim_rows + observed.read_rows);
                assert_eq!(bytes.measure, observed.memory);
                assert_eq!(
                    entries.limit_value,
                    bounds.limit(precision_resource_bounds::ResourceBound::EntryCount)
                );
                assert_eq!(
                    bytes.limit_value,
                    bounds.limit(precision_resource_bounds::ResourceBound::PassMemory)
                );
                Ok::<_, JournalError>(ControlFlow::Continue(ControlFlow::<()>::Continue(())))
            })?;
            let ControlFlow::Continue(visited) = visited else {
                return Ok(ControlFlow::Break(()));
            };
            let visited = visited?;
            assert!(visited.is_continue());
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        })
        .unwrap();
    assert!(matches!(outcome, ControlFlow::Continue(Ok(()))));
}

#[test]
fn metadata_page_keeps_one_committed_snapshot_when_the_live_journal_publishes_a_same_recipe_candidate()
 {
    let project = Project::new();
    let (namespace, first) = publish(&project.journal, "metadata-page-recipe", 0x20);
    assert!(matches!(first, PublicationOutcome::Stored { .. }));
    let original = summary(&project.journal, namespace);
    let original_production =
        super::metadata::inspect(&project.journal, namespace, NamespaceSource::Observed)[1];
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let checkpoints = Cell::new(0);
    let checkpoint = || {
        checkpoints.set(checkpoints.get() + 1);
        Ok(())
    };
    let request = NamespaceMetadataPageRequest::builder()
        .source(NamespaceSource::Observed)
        .limit(1)
        .build();
    let mut examined_binding = None;
    let outcome = project
        .journal
        .with_namespace_metadata_page(&request, &memory, &checkpoint, |page| {
            assert_eq!(page.len(), 1);
            assert!(!page.is_empty());
            assert_eq!(page.source(), NamespaceSource::Observed);
            examined_binding = Some(page.binding());
            let (same, candidate) = publish_with_refusals(
                &project.journal,
                "metadata-page-recipe",
                &[0x10000, 0x10001],
            );
            assert_eq!(same, namespace);
            assert!(matches!(candidate, PublicationOutcome::Excluded { .. }));
            let mut actual = None;
            let visited = page.visit(&checkpoint, |source| {
                assert_eq!(source.namespace(), namespace);
                assert!(source.available());
                assert_eq!(
                    source.confirmed_content_digest(&checkpoint)?,
                    ControlFlow::Continue(Some(original.content_digest))
                );
                let production = source
                    .visit_production(&checkpoint, |_, value| {
                        let _hash = memory.reserve(size_of::<HashSink>() as u64).unwrap();
                        let mut hash = HashSink::new();
                        emit_scoped(value, EmissionMode::Record, &mut hash).unwrap();
                        actual = Some(hash.finish());
                        Ok::<_, JournalError>(ControlFlow::Continue(()))
                    })?
                    .map_continue(|result| result.expect("available production"));
                let ControlFlow::Continue(production) = production else {
                    return Ok(ControlFlow::Break(()));
                };
                production?;
                Ok::<_, JournalError>(ControlFlow::Continue(ControlFlow::<()>::Continue(())))
            })?;
            let ControlFlow::Continue(visited) = visited else {
                return Ok(ControlFlow::Break(()));
            };
            let visited = visited?;
            assert!(visited.is_continue());
            assert_eq!(actual, Some(original_production));
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        })
        .unwrap();
    assert!(matches!(outcome, ControlFlow::Continue(Ok(()))));
    assert!(checkpoints.get() > 0);
    assert_eq!(memory.retained_bytes(), 32);
    let observed = summary(&project.journal, namespace);
    assert_eq!(observed.recipe, original.recipe);
    assert_ne!(observed.content_digest, original.content_digest);
    assert_ne!(observed.memory, original.memory);
    let confirmed_production =
        super::metadata::inspect(&project.journal, namespace, NamespaceSource::Confirmed)[1];
    assert_eq!(confirmed_production, original_production);
    assert_confirmed_measures(&project.journal, &memory, &checkpoint, &observed);
    let stale = NamespaceMetadataPageRequest::builder()
        .source(NamespaceSource::Observed)
        .binding(examined_binding.unwrap())
        .limit(1)
        .build();
    let mut consumed = false;
    let refused =
        project
            .journal
            .with_namespace_metadata_page(&stale, &memory, &checkpoint, |_| {
                consumed = true;
                Ok::<_, JournalError>(ControlFlow::Continue(()))
            });
    assert!(matches!(
        refused,
        Err(JournalError::Derived(DerivedError::StaleCursor))
    ));
    assert!(!consumed);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn metadata_continuations_reject_cross_role_and_producing_recipe_refresh_without_changing_payload_tokens()
 {
    use precision_journal::{EvidenceKind, PayloadPageRequest};

    let project = Project::new();
    let (namespace, outcome) = publish(&project.journal, "metadata-binding-original", 0x20);
    assert!(matches!(outcome, PublicationOutcome::Stored { .. }));
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let request = |source, binding| {
        NamespaceMetadataPageRequest::builder()
            .source(source)
            .maybe_binding(binding)
            .limit(1)
            .build()
    };
    let mut bindings = Vec::new();
    for source in [NamespaceSource::Observed, NamespaceSource::Confirmed] {
        let binding = project
            .journal
            .with_namespace_metadata_page(&request(source, None), &memory, &|| Ok(()), |page| {
                Ok::<_, JournalError>(ControlFlow::Continue(page.binding()))
            })
            .unwrap();
        let ControlFlow::Continue(binding) = binding else {
            panic!("metadata page stopped")
        };
        let binding = binding.unwrap();
        bindings.push(binding);
    }
    assert_ne!(bindings[0], bindings[1]);
    let mut projected = false;
    let cross_role = project.journal.with_namespace_metadata_page(
        &request(NamespaceSource::Confirmed, Some(bindings[0])),
        &memory,
        &|| Ok(()),
        |_| {
            projected = true;
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        },
    );
    assert!(matches!(
        cross_role,
        Err(JournalError::Derived(DerivedError::StaleCursor))
    ));
    assert!(!projected);
    let payload_request = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Confirmed)
        .limit(16)
        .build();
    let before = project
        .journal
        .namespace_rows_page_from(&payload_request, EvidenceKind::Refusal)
        .unwrap()
        .continue_value()
        .expect("page completed")
        .unwrap();
    assert_ne!(
        before.items,
        [] as [(usize, precision_journal::NamespaceEvidence); 0]
    );
    let (same, refreshed) = publish(&project.journal, "metadata-binding-refreshed", 0x20);
    assert_eq!(same, namespace);
    assert!(matches!(refreshed, PublicationOutcome::Stored { .. }));
    for (index, source) in [NamespaceSource::Observed, NamespaceSource::Confirmed]
        .into_iter()
        .enumerate()
    {
        let stale = project.journal.with_namespace_metadata_page(
            &request(source, Some(bindings[index])),
            &memory,
            &|| Ok(()),
            |_| Ok::<_, JournalError>(ControlFlow::Continue(())),
        );
        assert!(matches!(
            stale,
            Err(JournalError::Derived(DerivedError::StaleCursor))
        ));
    }
    let after = project
        .journal
        .namespace_rows_page_from(&payload_request, EvidenceKind::Refusal)
        .unwrap()
        .continue_value()
        .expect("page completed")
        .unwrap();
    assert_eq!(before.items, after.items);
    assert_eq!(before.binding, after.binding);
    assert_eq!(memory.retained_bytes(), 0);
}
