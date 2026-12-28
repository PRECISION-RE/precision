//! Original confirmed production bytes survive an admitted divergent observed result.

use std::collections::BTreeMap;

use precision_binary_model::VirtualAddress;
use precision_claims::{NamespaceId, NativeQualificationRefusal};
use precision_journal::{
    AppendRequest, Journal, ManifestEdit, NamespaceState, NamespaceSummary, PendingCause,
    PublicationOutcome, PublicationResources,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::KeyValue;
use precision_store_redb::RedbStore;

use super::support::{call_then_memory_code, native_selectors, select_request};
use crate::common::native_publication::native_fixture_of_package;
use crate::common::{Project, person};
use precision_fixtures::all_table_rows;

const LOGICAL_NAMESPACE_KEY_BYTES: usize = 32;
const IMMUTABLE_SOURCE_KEY_BYTES: usize = 64;

mod lifecycle;
mod metadata;
mod metadata_pages;
mod pages_deadline;
mod usage;

#[test]
fn observed_and_confirmed_payload_pages_keep_independent_role_bindings_across_drift_and_refresh() {
    use precision_journal::{
        DerivedError, EvidenceKind, JournalError, NamespaceSource, PayloadPageRequest,
    };

    let project = Project::new();
    let (namespace, first) = publish(&project.journal, "role-pages-first", 0x20);
    assert!(matches!(first, PublicationOutcome::Stored { .. }));
    let request = |source, binding| {
        PayloadPageRequest::builder()
            .namespace(namespace)
            .source(source)
            .maybe_binding(binding)
            .limit(16)
            .build()
    };
    let page = |source, binding| {
        project
            .journal
            .namespace_rows_page_from(&request(source, binding), EvidenceKind::Refusal)
            .unwrap()
            .continue_value()
            .expect("rows page completed")
            .unwrap()
    };
    let initial_observed = page(NamespaceSource::Observed, None);
    let initial_confirmed = page(NamespaceSource::Confirmed, None);
    assert_eq!(initial_observed.items, initial_confirmed.items);
    assert_ne!(
        initial_confirmed.items,
        [] as [(usize, precision_journal::NamespaceEvidence); 0]
    );
    assert_ne!(initial_observed.binding, initial_confirmed.binding);
    assert!(matches!(
        project.journal.namespace_rows_page_from(
            &request(NamespaceSource::Confirmed, Some(initial_observed.binding)),
            EvidenceKind::Refusal,
        ),
        Err(JournalError::Derived(DerivedError::StaleCursor))
    ));

    let (same_namespace, divergent) = publish(&project.journal, "role-pages-second", 0x30);
    assert_eq!(same_namespace, namespace);
    assert!(matches!(divergent, PublicationOutcome::Excluded { .. }));
    let actual = page(NamespaceSource::Observed, None);
    let confirmed = page(NamespaceSource::Confirmed, Some(initial_confirmed.binding));
    assert_eq!(confirmed.items, initial_confirmed.items);
    assert_eq!(confirmed.binding, initial_confirmed.binding);
    assert_ne!(actual.items, confirmed.items);
    assert!(matches!(
        project.journal.namespace_rows_page_from(
            &request(NamespaceSource::Observed, Some(initial_observed.binding)),
            EvidenceKind::Refusal,
        ),
        Err(JournalError::Derived(DerivedError::StaleCursor))
    ));

    let (_, refreshed) = publish(&project.journal, "role-pages-third", 0x30);
    assert!(matches!(refreshed, PublicationOutcome::Excluded { .. }));
    let refreshed_observed = page(NamespaceSource::Observed, Some(actual.binding));
    assert_eq!(refreshed_observed.items, actual.items);
    assert_eq!(refreshed_observed.binding, actual.binding);
    let still_confirmed = page(NamespaceSource::Confirmed, Some(initial_confirmed.binding));
    assert_eq!(still_confirmed.items, initial_confirmed.items);
}

#[test]
fn explicit_role_pages_inspect_all_six_kinds_and_resume_claims_without_cross_role_reuse() {
    use precision_journal::{EvidenceKind, NamespaceSource, PayloadPageRequest};

    let project = Project::new();
    let (namespace, outcome) = publish(&project.journal, "complete-role-pages", 0x20);
    assert!(matches!(outcome, PublicationOutcome::Stored { .. }));
    for source in [NamespaceSource::Observed, NamespaceSource::Confirmed] {
        let request = PayloadPageRequest::builder()
            .namespace(namespace)
            .source(source)
            .limit(16)
            .build();
        for kind in [
            EvidenceKind::Read,
            EvidenceKind::Reference,
            EvidenceKind::ReturnRead,
            EvidenceKind::ReturnQuery,
            EvidenceKind::Refusal,
        ] {
            let page = project
                .journal
                .namespace_rows_page_from(&request, kind)
                .unwrap()
                .continue_value()
                .expect("rows page completed")
                .unwrap();
            assert!(
                !page.items.is_empty(),
                "the fixture must contain actual {kind:?} payload"
            );
        }
        let first_request = PayloadPageRequest::builder()
            .namespace(namespace)
            .source(source)
            .limit(1)
            .build();
        let first = project
            .journal
            .namespace_claims_page_from(&first_request)
            .unwrap()
            .continue_value()
            .expect("claims page completed")
            .unwrap();
        assert_eq!(first.items.len(), 1);
        let second_request = PayloadPageRequest::builder()
            .namespace(namespace)
            .source(source)
            .binding(first.binding)
            .after(first.items[0].id())
            .limit(16)
            .build();
        let second = project
            .journal
            .namespace_claims_page_from(&second_request)
            .unwrap()
            .continue_value()
            .expect("claims page completed")
            .unwrap();
        assert_ne!(second.items, [] as [precision_claims::Claim; 0]);
        assert!(
            second
                .items
                .iter()
                .all(|claim| claim.id() > first.items[0].id())
        );
        assert_eq!(first.binding, second.binding);
    }
}

#[test]
fn a_pending_producer_without_a_baseline_reports_unavailable_instead_of_empty_confirmed_pages() {
    use precision_journal::{EvidenceKind, NamespaceSource, PayloadPageRequest};

    let project = Project::new();
    let fixture = native_fixture_of_package(&call_then_memory_code(), "unavailable-role-pages");
    let namespace = fixture.recipe.namespace().unwrap();
    let capability = project
        .journal
        .register_native_producer(fixture.recipe)
        .unwrap();
    let expected = project
        .journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("analysis summary completed")
        .revision;
    project
        .journal
        .producer_pending(&capability, expected, PendingCause::ReconstructionRequired)
        .unwrap()
        .continue_value()
        .expect("pending publication completed");
    let pending = summary(&project.journal, namespace);
    assert!(matches!(pending.state, NamespaceState::Pending { .. }));
    assert_eq!(pending.read_revision, None);
    assert_eq!(pending.confirmed_content_digest, None);
    let claims = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Confirmed)
        .limit(1)
        .build();
    assert!(
        project
            .journal
            .namespace_claims_page_from(&claims)
            .unwrap()
            .continue_value()
            .expect("claims page completed")
            .is_none()
    );
    let rows = PayloadPageRequest::builder()
        .namespace(namespace)
        .source(NamespaceSource::Confirmed)
        .limit(1)
        .build();
    assert!(
        project
            .journal
            .namespace_rows_page_from(&rows, EvidenceKind::Read)
            .unwrap()
            .continue_value()
            .expect("rows page completed")
            .is_none()
    );
}

fn publish(
    journal: &Journal<RedbStore>,
    package: &str,
    refusal_offset: u64,
) -> (NamespaceId, PublicationOutcome) {
    publish_with_refusals(journal, package, &[refusal_offset])
}

fn publish_with_refusals(
    journal: &Journal<RedbStore>,
    package: &str,
    refusal_offsets: &[u64],
) -> (NamespaceId, PublicationOutcome) {
    let mut fixture = native_fixture_of_package(&call_then_memory_code(), package);
    for refusal_offset in refusal_offsets {
        fixture
            .qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(
                    precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + *refusal_offset,
                ),
            });
    }
    let namespace = fixture.recipe.namespace().unwrap();
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let reads = fixture
        .certificate(&snapshot, &native_selectors(&fixture.qualification))
        .unwrap();
    let outcome = journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication completed");
    (namespace, outcome)
}

fn summary(journal: &Journal<RedbStore>, namespace: NamespaceId) -> NamespaceSummary {
    journal
        .namespace_summaries_page(None, None, usize::MAX)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .into_iter()
        .find(|item| item.namespace == namespace)
        .unwrap()
}

fn original_production_rows(
    rows: BTreeMap<String, Vec<KeyValue>>,
) -> BTreeMap<String, Vec<KeyValue>> {
    rows.into_iter()
        .filter(|(name, _)| {
            [
                "derived-items-",
                "derived-owners-",
                "derived-elements-",
                "derived-attestations-",
            ]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        })
        .collect()
}

fn assert_retained(
    original: &BTreeMap<String, Vec<KeyValue>>,
    actual: &BTreeMap<String, Vec<KeyValue>>,
) {
    for (table, rows) in original {
        for row in rows {
            assert!(
                actual.get(table).is_some_and(|stored| stored.contains(row)),
                "original confirmed row disappeared: table={table}, key={:02x?}",
                row.key(),
            );
        }
    }
}

/// The immutable production rows of `original`, by table.
///
/// One production and one namespace control are expected.
fn production_envelopes(
    original: &BTreeMap<String, Vec<KeyValue>>,
) -> BTreeMap<String, Vec<KeyValue>> {
    let original_envelopes: BTreeMap<_, _> = original
        .iter()
        .filter(|(name, _)| name.starts_with("derived-namespaces-"))
        .map(|(name, rows)| {
            (
                name.clone(),
                rows.iter()
                    .filter(|row| row.key().len() == IMMUTABLE_SOURCE_KEY_BYTES)
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    assert_eq!(original_envelopes.values().map(Vec::len).sum::<usize>(), 1);
    let controls = original
        .iter()
        .filter(|(name, _)| name.starts_with("derived-namespaces-"))
        .flat_map(|(_, rows)| rows)
        .filter(|row| row.key().len() == LOGICAL_NAMESPACE_KEY_BYTES)
        .count();
    assert_eq!(controls, 1);
    original_envelopes
}

/// Expects the producing row of `namespace` to hold the recipe of `confirmed` and the digest of its attestation.
fn assert_original_binding(
    original: &BTreeMap<String, Vec<KeyValue>>,
    original_envelopes: &BTreeMap<String, Vec<KeyValue>>,
    namespace: NamespaceId,
    confirmed: &NamespaceSummary,
) {
    let envelope = original_envelopes.values().flatten().next().unwrap();
    assert_eq!(
        &envelope.key()[..LOGICAL_NAMESPACE_KEY_BYTES],
        namespace.identity().digest()
    );
    let producing: serde_json::Value = serde_json::from_slice(envelope.value()).unwrap();
    assert_eq!(
        producing["namespace"],
        serde_json::to_value(namespace).unwrap()
    );
    assert_eq!(
        producing["recipe"],
        serde_json::to_value(&confirmed.recipe).unwrap()
    );
    let attestation = original
        .iter()
        .filter(|(name, _)| name.starts_with("derived-attestations-"))
        .flat_map(|(_, rows)| rows)
        .find(|row| row.key() == envelope.key())
        .unwrap();
    assert_eq!(
        producing["producing_attestation"],
        serde_json::to_value(precision_binary_model::InputIdentity::of_content(
            attestation.value()
        ))
        .unwrap()
    );
    println!(
        "coherent K3 producing binding={}",
        serde_json::to_string(confirmed).unwrap()
    );
    for (table, rows) in original_envelopes {
        for row in rows {
            println!(
                "original raw envelope table={table}, key={:02x?}, bytes={:02x?}",
                row.key(),
                row.value()
            );
        }
    }
}

/// Expects as many item and index rows as the header of `confirmed` counts.
fn assert_original_items(original: &BTreeMap<String, Vec<KeyValue>>, confirmed: &NamespaceSummary) {
    for (kind, expected) in [
        (1, confirmed.claim_rows),
        (2, confirmed.read_rows),
        (3, confirmed.reference_rows),
        (4, confirmed.return_read_rows),
        (5, confirmed.return_query_rows),
        (6, confirmed.refusal_rows),
    ] {
        let actual = original
            .iter()
            .filter(|(name, _)| name.starts_with("derived-items-"))
            .flat_map(|(_, rows)| rows)
            .filter(|row| row.key().get(IMMUTABLE_SOURCE_KEY_BYTES) == Some(&kind))
            .count();
        assert_eq!(u64::try_from(actual).unwrap(), expected);
        println!("original raw kind={kind}, rows={actual}");
    }
    for role in ["owners", "elements"] {
        let actual = original
            .iter()
            .filter(|(name, _)| name.starts_with(&format!("derived-{role}-")))
            .map(|(_, rows)| rows.len())
            .sum::<usize>();
        assert_eq!(u64::try_from(actual).unwrap(), confirmed.claim_rows);
        println!("original raw index={role}, rows={actual}");
    }
}

#[test]
fn original_confirmed_rows_survive_same_recipe_drift_after_hold_and_restart() {
    let project = Project::new();
    let (namespace, initial) = publish(&project.journal, "confirmed-edition-first", 0x20);
    assert!(matches!(initial, PublicationOutcome::Stored { .. }));
    let first = summary(&project.journal, namespace);
    project
        .journal
        .append(&select_request(&first.recipe))
        .unwrap()
        .continue_value()
        .expect("selection completed");
    let before_refresh = summary(&project.journal, namespace);
    let (refreshed_namespace, refresh) =
        publish(&project.journal, "confirmed-edition-second", 0x20);
    assert_eq!(refreshed_namespace, namespace);
    assert!(matches!(refresh, PublicationOutcome::Stored { .. }));
    let confirmed = summary(&project.journal, namespace);
    assert_eq!(confirmed.state, NamespaceState::Current);
    assert_eq!(confirmed.content_digest, before_refresh.content_digest);
    assert_eq!(confirmed.read_revision, before_refresh.read_revision);
    assert_ne!(confirmed.recipe, before_refresh.recipe);
    assert!(confirmed.producing_resources.is_some());
    for count in [
        confirmed.claim_rows,
        confirmed.read_rows,
        confirmed.reference_rows,
        confirmed.return_read_rows,
        confirmed.return_query_rows,
        confirmed.refusal_rows,
    ] {
        assert!(
            count > 0,
            "the original fixture must populate all six kinds"
        );
    }
    let (project, original) = project.read_closed(all_table_rows);
    let original_envelopes = production_envelopes(&original);
    assert_original_binding(&original, &original_envelopes, namespace, &confirmed);
    assert_original_items(&original, &confirmed);
    let original = original_production_rows(original);
    for role in ["items", "owners", "elements", "attestations"] {
        assert!(original.iter().any(|(name, rows)| {
            name.starts_with(&format!("derived-{role}-")) && !rows.is_empty()
        }));
    }
    let project = project.reopened_with_bounds(
        ResourceBounds::builder()
            .entry_count(confirmed.claim_rows + confirmed.read_rows - 1)
            .build(),
    );
    project
        .journal
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(Vec::new())
                .manifest_edits(vec![ManifestEdit::add_input(
                    precision_binary_model::InputIdentity::of_content(b"hold edition baseline"),
                )])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
    assert!(matches!(
        summary(&project.journal, namespace).state,
        NamespaceState::Pending {
            cause: PendingCause::RetentionBound { .. }
        }
    ));
    let (project, held) = project.read_closed(all_table_rows);
    assert_retained(&original, &held);
    let project = project.reopened_with_bounds(ResourceBounds::default());
    let (project, restarted) = project.read_closed(all_table_rows);
    assert_retained(&original, &restarted);
    let (observed_namespace, outcome) = publish(&project.journal, "confirmed-edition-second", 0x21);
    assert_eq!(observed_namespace, namespace);
    assert!(matches!(outcome, PublicationOutcome::Excluded { .. }));
    let observed = summary(&project.journal, namespace);
    assert!(matches!(
        observed.state,
        NamespaceState::Pending {
            cause: PendingCause::Drift { .. }
        }
    ));
    assert_eq!(observed.recipe, confirmed.recipe);
    assert_eq!(
        observed.confirmed_content_digest,
        Some(confirmed.content_digest)
    );
    assert_ne!(observed.content_digest, confirmed.content_digest);
    let project = project.reopened();
    let (_, after_drift) = project.read_closed(all_table_rows);
    assert_retained(&original, &after_drift);
    assert_retained(&original_envelopes, &after_drift);
}
