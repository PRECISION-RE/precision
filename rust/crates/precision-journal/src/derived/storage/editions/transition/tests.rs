use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBounds, RunAttestation};
use precision_store::{Store, StoreRead, StoreWriter};
use precision_store_redb::RedbStore;

use super::*;
use crate::NamespaceSource;
use crate::constants::STATE_TABLE;
use crate::derived::storage::editions::control::NamespaceControl;
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::namespace_candidate::NamespaceCandidate;
use crate::derived::storage::editions::resolve::read_production_facts;
use crate::derived::storage::editions::tests::item_fixture::all_kinds_candidate;
use crate::derived::storage::editions::tests::raw_tables::snapshot;
use crate::derived::storage::namespace_rows::namespace_parts;
use crate::derived::{FamilyTables, NamespaceEvidenceMemo};
use crate::schema::{FamilyGeneration, NamespaceRoute};
use crate::{DerivedNamespace, JournalError, NamespaceState, PendingCause};

fn publish(
    store: &RedbStore,
    tables: &FamilyTables,
    candidate: &DerivedNamespace,
    baseline: precision_binary_model::InputIdentity,
    state: &NamespaceState,
    complete: impl FnOnce() -> Result<(), JournalError>,
) -> Result<(), TransitionError> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let namespace = candidate.recipe.namespace().unwrap();
    let attestation = RunAttestation::default();
    let mut writer = store.write().unwrap();
    let mut plan = PreparedNamespaceChange::prepare(
        &writer,
        &NamespaceChange::builder()
            .namespace(namespace)
            .tables(tables)
            .candidate(NamespaceCandidate::from(candidate))
            .attestation(&attestation)
            .state(state)
            .confirmed_digest(baseline)
            .build(),
        &memory,
        &mut || Ok(()),
    )?
    .continue_value()
    .expect("preparation completed");
    assert!(plan.stage_rows(&mut writer, &mut || Ok(()))?.is_continue());
    writer
        .put(
            STATE_TABLE,
            &NamespaceRoute::key(namespace.identity().digest()),
            &NamespaceRoute::of(tables.generation()).encode(),
        )
        .map_err(JournalError::from)?;
    complete()?;
    writer
        .commit()
        .map_err(|source| JournalError::CommitUncertain {
            sequence: None,
            source,
        })?;
    drop(plan);
    assert_eq!(memory.retained_bytes(), 0);
    Ok(())
}

fn digest(candidate: &DerivedNamespace) -> precision_binary_model::InputIdentity {
    namespace_parts(candidate.recipe.namespace().unwrap(), candidate)
        .unwrap()
        .0
        .content_digest
}

fn change_claims(candidate: &mut DerivedNamespace) {
    candidate.claims.pop().unwrap();
    candidate.evidence = Some(
        NamespaceEvidenceMemo::of(
            candidate.recipe.namespace().unwrap(),
            &candidate.reads,
            candidate.qualification.as_ref().unwrap(),
        )
        .unwrap(),
    );
}

/// Publishes `previous` with other claims, pending on its drift from the confirmed `baseline`.
fn publish_drift(
    store: &RedbStore,
    tables: &FamilyTables,
    previous: &DerivedNamespace,
    baseline: InputIdentity,
) -> DerivedNamespace {
    let mut candidate = previous.clone();
    change_claims(&mut candidate);
    let drift = NamespaceState::Pending {
        cause: PendingCause::Drift {
            confirmed: baseline,
            observed: digest(&candidate),
        },
    };
    publish(store, tables, &candidate, baseline, &drift, || Ok(())).unwrap();
    candidate
}

/// Whether the physical key of a row of `table` names the production `edition_key`.
fn names_edition(tables: &FamilyTables, table: &str, key: &[u8], edition_key: &[u8]) -> bool {
    use crate::derived::storage::editions::location::EDITION_KEY_BYTES;
    use crate::derived::storage::keys::NAMESPACE_KEY_LEN;

    if table == tables.owners().unwrap().as_str() {
        key.get(NAMESPACE_KEY_LEN..) == Some(edition_key)
    } else if table == tables.elements().unwrap().as_str() {
        key.len()
            .checked_sub(EDITION_KEY_BYTES + NAMESPACE_KEY_LEN)
            .and_then(|start| key.get(start..start + edition_key.len()))
            == Some(edition_key)
    } else {
        key.starts_with(edition_key)
    }
}

/// Edition and content digest of the production `source` names, once every item row of it verified.
fn verified_role(
    reader: &impl StoreRead,
    tables: &FamilyTables,
    namespace: precision_claims::NamespaceId,
    source: NamespaceSource,
) -> (EditionIdentity, InputIdentity) {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let ControlFlow::Continue(Some(facts)) =
        read_production_facts(reader, tables, namespace, source, &memory).unwrap()
    else {
        panic!("expected the facts of {source:?} without a stop")
    };
    let items = facts
        .verify_items(reader, &mut || Ok(()))
        .unwrap()
        .continue_value()
        .unwrap();
    assert_eq!(items.unverified, None);
    drop(items);
    (facts.location.edition, facts.measures.content_digest())
}

/// Requires that neither the production `edition_key` nor its attestation is stored.
fn assert_released(reader: &impl StoreRead, tables: &FamilyTables, edition_key: &[u8]) {
    for table in [tables.namespaces().unwrap(), tables.attestations().unwrap()] {
        assert_eq!(reader.get(table, edition_key).unwrap(), None);
    }
}

#[test]
fn divergence_retains_exact_confirmed_a_and_only_the_latest_observed_candidate() {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("roles.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let a = all_kinds_candidate();
    let namespace = a.recipe.namespace().unwrap();
    let baseline = digest(&a);
    publish(
        &store,
        &tables,
        &a,
        baseline,
        &NamespaceState::Current,
        || Ok(()),
    )
    .unwrap();
    let raw_a = snapshot(&store.read().unwrap());
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let old_control =
        NamespaceControl::read_stored(&store.read().unwrap(), &tables, &namespace, &memory)
            .unwrap()
            .continue_value()
            .expect("control read completed");
    let a_edition = old_control.references().observed();
    assert_eq!(old_control.references().confirmed(), Some(a_edition));
    drop(old_control);
    let b = publish_drift(&store, &tables, &a, baseline);
    let after_b = snapshot(&store.read().unwrap());
    let control =
        NamespaceControl::read_stored(&store.read().unwrap(), &tables, &namespace, &memory)
            .unwrap()
            .continue_value()
            .expect("control read completed");
    let b_edition = control.references().observed();
    assert_ne!(a_edition, b_edition);
    assert_eq!(control.references().confirmed(), Some(a_edition));
    assert!(!control.references().current());
    drop(control);
    for (table, rows) in &raw_a {
        let after = &after_b[table];
        for row in rows {
            if row.key() != namespace.identity().digest() {
                assert!(after.contains(row), "original A row lost from {table}");
            }
        }
    }
    let c = publish_drift(&store, &tables, &b, baseline);
    let reader = store.read().unwrap();
    let control = NamespaceControl::read_stored(&reader, &tables, &namespace, &memory)
        .unwrap()
        .continue_value()
        .expect("control read completed");
    assert_ne!(control.references().observed(), b_edition);
    assert_eq!(control.references().confirmed(), Some(a_edition));
    let b_key = crate::derived::storage::editions::location::EditionLocation {
        namespace,
        edition: b_edition,
    }
    .key();
    let after_c = snapshot(&reader);
    assert_obsolete_rows_removed(&tables, &after_b, &after_c, &b_key);
    let (observed_edition, _) =
        verified_role(&reader, &tables, namespace, NamespaceSource::Observed);
    assert_ne!(observed_edition, b_edition);
    assert_released(&reader, &tables, &b_key);
    let confirmed = verified_role(&reader, &tables, namespace, NamespaceSource::Confirmed);
    assert_eq!(confirmed, (a_edition, baseline));
    drop(reader);
    drop(control);
    publish(
        &store,
        &tables,
        &c,
        digest(&c),
        &NamespaceState::Current,
        || Ok(()),
    )
    .unwrap();
    let reader = store.read().unwrap();
    let control = NamespaceControl::read_stored(&reader, &tables, &namespace, &memory)
        .unwrap()
        .continue_value()
        .expect("control read completed");
    assert_eq!(
        control.references().confirmed(),
        Some(control.references().observed())
    );
    assert!(control.references().current());
    let a_key = crate::derived::storage::editions::location::EditionLocation {
        namespace,
        edition: a_edition,
    }
    .key();
    assert_released(&reader, &tables, &a_key);
}

fn assert_obsolete_rows_removed(
    tables: &FamilyTables,
    after_b: &std::collections::BTreeMap<String, Vec<precision_store::KeyValue>>,
    after_c: &std::collections::BTreeMap<String, Vec<precision_store::KeyValue>>,
    b_key: &[u8],
) {
    for (table, rows) in after_b {
        for row in rows {
            let owned_by_b = names_edition(tables, table, row.key(), b_key);
            if owned_by_b {
                assert!(
                    after_c[table]
                        .iter()
                        .all(|current| current.key() != row.key()),
                    "obsolete B source row remains in {table}"
                );
            }
        }
    }
}

#[test]
fn a_completion_refusal_rolls_back_new_source_roles_and_obsolete_source_release() {
    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("role-refusal.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let a = all_kinds_candidate();
    let baseline = digest(&a);
    publish(
        &store,
        &tables,
        &a,
        baseline,
        &NamespaceState::Current,
        || Ok(()),
    )
    .unwrap();
    let mut b = a.clone();
    change_claims(&mut b);
    let drift = NamespaceState::Pending {
        cause: PendingCause::Drift {
            confirmed: baseline,
            observed: digest(&b),
        },
    };
    publish(&store, &tables, &b, baseline, &drift, || Ok(())).unwrap();
    let before = snapshot(&store.read().unwrap());
    let mut c = b.clone();
    change_claims(&mut c);
    let drift = NamespaceState::Pending {
        cause: PendingCause::Drift {
            confirmed: baseline,
            observed: digest(&c),
        },
    };
    let refused = publish(&store, &tables, &c, baseline, &drift, || {
        Err(JournalError::NamespaceRouteMissing)
    });
    assert!(matches!(
        refused,
        Err(TransitionError::Source(JournalError::NamespaceRouteMissing))
    ));
    assert_eq!(snapshot(&store.read().unwrap()), before);
}

#[test]
fn a_fence_remains_protection_even_when_a_route_also_names_its_family() {
    use crate::derived::storage::editions::release::ReleaseError;
    use crate::schema::NamespaceFence;

    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("fenced-role.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let a = all_kinds_candidate();
    let namespace = a.recipe.namespace().unwrap();
    publish(
        &store,
        &tables,
        &a,
        digest(&a),
        &NamespaceState::Current,
        || Ok(()),
    )
    .unwrap();
    let mut writer = store.write().unwrap();
    let fence = NamespaceFence::of(tables.generation(), 0, 0, 0, 0);
    writer
        .put(
            STATE_TABLE,
            &NamespaceFence::key(namespace.identity().digest(), tables.generation()),
            &fence.encode(),
        )
        .unwrap();
    writer.commit().unwrap();
    let before = snapshot(&store.read().unwrap());
    let mut b = a.clone();
    change_claims(&mut b);
    let refused = publish(
        &store,
        &tables,
        &b,
        digest(&b),
        &NamespaceState::Current,
        || Ok(()),
    );
    assert!(
        matches!(refused, Err(TransitionError::Release(ReleaseError::Protected { location }))
        if location.namespace == namespace)
    );
    assert_eq!(snapshot(&store.read().unwrap()), before);
}

#[test]
fn the_control_comparison_uses_the_writer_after_an_earlier_replacement() {
    use super::control_record::PreparedControl;
    use precision_project_format::encode_record;

    let directory = tempfile::tempdir().unwrap();
    let store = RedbStore::open(&directory.path().join("control.redb")).unwrap();
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let table = tables.namespaces().unwrap();
    let original = all_kinds_candidate();
    let namespace = original.recipe.namespace().unwrap();
    let identity = namespace.identity();
    let key = identity.digest();
    let baseline = digest(&original);
    publish(
        &store,
        &tables,
        &original,
        baseline,
        &NamespaceState::Current,
        || Ok(()),
    )
    .unwrap();
    let before_drift = store.read().unwrap();
    let old = before_drift.get(table, key).unwrap().unwrap();
    let observed = publish_drift(&store, &tables, &original, baseline);
    let state = NamespaceState::Pending {
        cause: PendingCause::Drift {
            confirmed: baseline,
            observed: digest(&observed),
        },
    };

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let committed = store.read().unwrap();
    let mut writer = store.write().unwrap();
    let roles = NamespaceControl::read_stored(&writer, &tables, &namespace, &memory)
        .unwrap()
        .continue_value()
        .unwrap();
    let pending = NamespaceControl {
        observed: roles.references().observed(),
        confirmed: roles.references().confirmed(),
        state: &state,
    };
    let confirmed = NamespaceControl {
        observed: pending.observed,
        confirmed: Some(pending.observed),
        state: &NamespaceState::Current,
    };
    drop(roles);
    let before = encode_record(&pending).unwrap();
    assert_ne!(before, old);
    assert_eq!(committed.get(table, key).unwrap().unwrap(), before);
    assert_eq!(writer.get(table, key).unwrap().unwrap(), before);

    // Restoration must be a write even though its bytes equal the committed snapshot.
    for (proposal, expected_writes) in [
        (pending.clone(), 0),
        (confirmed.clone(), 1),
        (confirmed, 0),
        (pending, 1),
    ] {
        let expected = encode_record(&proposal).unwrap();
        let prior = writer.get(table, key).unwrap().unwrap();
        let control =
            PreparedControl::prepare(&writer, &tables, namespace, proposal, &memory, &mut || {
                Ok(())
            })
            .unwrap()
            .continue_value()
            .unwrap();
        let figures = control.writes();
        assert_eq!(figures.written, expected_writes);
        if expected_writes == 1 {
            assert_eq!(figures.removed, (key.len() + prior.len()) as u64);
            assert_eq!(figures.added, (key.len() + expected.len()) as u64);
        } else {
            assert_eq!(figures, crate::derived::accounting::RowDiff::default());
        }
        let staged = control
            .stage(&mut writer, &tables, &mut || Ok(()))
            .unwrap()
            .continue_value()
            .unwrap();
        assert_eq!(staged, figures);
        drop(control);
        assert_eq!(memory.retained_bytes(), 0);
        assert_eq!(writer.get(table, key).unwrap().unwrap(), expected);
        assert_eq!(committed.get(table, key).unwrap().unwrap(), before);
        assert_eq!(before_drift.get(table, key).unwrap().unwrap(), old);
    }
    writer.commit().unwrap();
    assert_eq!(
        store.read().unwrap().get(table, key).unwrap().unwrap(),
        before
    );
}
