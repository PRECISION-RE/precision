use super::recompute_completion::{
    LOW_MEMORY, assert_low_memory_stop, memory_for_both_publications, selected_completion_fixture,
    selected_completion_fixture_with_minima, selected_completion_fixture_with_parts,
};
use super::support::status;
use crate::support::{human, status_of, survives};
use precision_contract::precision::analysis::v1 as wire;
use precision_fixtures::read_table_rows;
use precision_journal::constants::{
    CACHE_RESULTS_TABLE, CACHE_STAMPS_TABLE, CHECKPOINTS_TABLE, ENTITIES_TABLE, JOURNAL_TABLE,
    MANIFEST_TABLE,
};
use precision_operations::InvocationState;
use std::sync::{
    Arc, Mutex, OnceLock, Weak,
    atomic::{AtomicUsize, Ordering},
};

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
async fn check_original_memory_state_witness(json: bool, observed: bool) {
    let who = human("native-batch", "alice");
    let raised = memory_for_both_publications(json).await;
    let reference = selected_completion_fixture(raised).await;
    let reference_response = super::support::recomputed(&reference, &who, json).await;
    assert_eq!(reference_response.results.len(), 2);
    assert!(!reference_response.stop.is_set());
    let reference_rows = reference
        .api
        .operations()
        .project()
        .journal()
        .with_store_read_for_tests(read_table_rows)
        .unwrap();
    let Some(wire::native_recompute_result::Outcome::Published(reference_a)) =
        &reference_response.results[0].outcome
    else {
        panic!("raised original A must publish")
    };

    let reference_selection = crate::support::status_of(reference.api.operations());
    let first_minimum = reference_selection
        .selected
        .iter()
        .find(|selected| selected.namespace.identity().to_string() == reference_a.namespace_id)
        .unwrap()
        .request
        .minimum_string_characters;
    let calibration_calls = Arc::new(AtomicUsize::new(0));
    let calibration = selected_completion_fixture_with_minima(
        raised,
        crate::support::observed_attested_native_parts(
            Arc::clone(&calibration_calls),
            Arc::new(|_| {}),
        ),
        &[first_minimum],
    )
    .await;
    assert_eq!(calibration_calls.load(Ordering::SeqCst), 0);
    let calibration_response = super::support::recomputed(&calibration, &who, json).await;
    assert_eq!(calibration_response.results.len(), 1);
    assert!(!calibration_response.stop.is_set());
    let a_calls = calibration_calls.load(Ordering::SeqCst);
    assert!(a_calls > 0);
    let live_operations = Arc::new(OnceLock::<
        Weak<
            precision_operations::Operations<
                precision_store_redb::RedbStore,
                precision_version_control_gix::GixVersionControl,
            >,
        >,
    >::new());
    let mid_a = Arc::new(Mutex::new(None));
    let observed_calls = Arc::new(AtomicUsize::new(0));
    let observer_operations = Arc::clone(&live_operations);
    let observer_mid_a = Arc::clone(&mid_a);
    let on_decode = Arc::new(move |ordinal: usize| {
        if ordinal == a_calls {
            let live = observer_operations.get().unwrap().upgrade().unwrap();
            let rows = live
                .project()
                .journal()
                .with_store_read_for_tests(read_table_rows)
                .unwrap();
            let status = status_of(&live);
            assert_eq!(
                status.catalog.namespaces.len(),
                1,
                "the first B decode must follow A's commit"
            );
            assert_eq!(
                status
                    .invocations
                    .iter()
                    .filter(|held| matches!(held.state, InvocationState::Completed { .. }))
                    .count(),
                1
            );
            assert!(
                observer_mid_a
                    .lock()
                    .unwrap()
                    .replace((rows, status))
                    .is_none()
            );
        }
    });
    let harness = if observed {
        selected_completion_fixture_with_parts(
            LOW_MEMORY,
            crate::support::observed_attested_native_parts(Arc::clone(&observed_calls), on_decode),
        )
        .await
    } else {
        selected_completion_fixture(LOW_MEMORY).await
    };
    live_operations
        .set(Arc::downgrade(harness.api.operations()))
        .unwrap();
    assert_eq!(observed_calls.load(Ordering::SeqCst), 0);

    let operations = harness.api.operations();
    let journal = operations.project().journal();
    let before = status_of(operations);
    let before_rows = journal.with_store_read_for_tests(read_table_rows).unwrap();
    let recipes = before
        .selected
        .iter()
        .map(|selected| {
            (
                selected.namespace,
                operations
                    .native_recipe(
                        selected.request.input,
                        &selected.request.additional_entries,
                        selected.request.minimum_string_characters,
                    )
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed"),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let response = super::support::recomputed(&harness, &who, json).await;
    let after = status_of(operations);
    let after_rows = journal.with_store_read_for_tests(read_table_rows).unwrap();
    // Capture every table before any outcome assertion can stop this witness.
    eprintln!(
        "original memory raw witness json={json} before={:?} after={:?}",
        before_rows
            .iter()
            .map(|(name, rows)| (name, rows.len()))
            .collect::<Vec<_>>(),
        after_rows
            .iter()
            .map(|(name, rows)| (name, rows.len()))
            .collect::<Vec<_>>()
    );
    if observed {
        let (mid_rows, mid_status) = mid_a
            .lock()
            .unwrap()
            .take()
            .expect("B first decode must capture committed A");
        assert_eq!(
            after_rows, mid_rows,
            "B refusal and global stop must leave every original table/name/key/value byte unchanged"
        );
        assert_eq!(after.catalog, mid_status.catalog);
        assert_eq!(after.attestations, mid_status.attestations);
        assert_eq!(after.owners, mid_status.owners);
        assert_eq!(after.revision, mid_status.revision);
        assert!(observed_calls.load(Ordering::SeqCst) > a_calls);
        eprintln!(
            "original memory same-call witness json={json} calibrated_a_calls={a_calls} actual_calls={} every_mid_a_table_equal=true",
            observed_calls.load(Ordering::SeqCst)
        );
    }
    survives(&response);
    assert_eq!(response.results.len(), 2);
    let Some(wire::native_recompute_result::Outcome::Published(a)) = &response.results[0].outcome
    else {
        panic!("original A must retain its complete publication")
    };
    let Some(wire::native_recompute_result::Outcome::Refused(b)) = &response.results[1].outcome
    else {
        panic!("the admitted original B must retain its real refusal")
    };
    assert_eq!(response.initiated_by, reference_response.initiated_by);
    assert_eq!(a.report, reference_a.report);
    assert!(a.report.is_set());
    assert_eq!(a.namespace_id, response.results[0].namespace_id);
    assert_eq!(a.read_revision, response.results[0].observed_revision);
    assert!(a.cache.is_set());
    assert!(matches!(a.publication.outcome,
        Some(wire::native_publication_outcome::Outcome::Stored(ref revision))
        if revision.canonical == a.read_revision.canonical && revision.derived == after.revision.derived.get()));
    assert_eq!(b.code, "resource_exhausted");
    eprintln!(
        "original memory actual causes json={json} b={} stop={}",
        b.message, response.stop.message
    );
    assert!(b.message.contains("limit is 250000 bytes"));
    assert_low_memory_stop(&response, json);
    assert_eq!(after.selected, before.selected);
    assert_eq!(after.revision.canonical, before.revision.canonical);
    assert_eq!(
        after.revision.derived.get(),
        before.revision.derived.get() + 1
    );
    assert_eq!(after.catalog.namespaces.len(), 1);
    let a_namespace = recipes
        .keys()
        .find(|namespace| namespace.identity().to_string() == a.namespace_id)
        .unwrap();
    let b_namespace = recipes
        .keys()
        .find(|namespace| namespace.identity().to_string() == response.results[1].namespace_id)
        .unwrap();
    assert_ne!(a_namespace, b_namespace);
    assert_eq!(
        *after.catalog.namespaces[a_namespace].state(),
        precision_journal::NamespaceState::Current
    );
    assert!(!after.catalog.namespaces.contains_key(b_namespace));
    assert_eq!(after.attestations.len(), 1);
    assert!(after.attestations.contains_key(a_namespace));
    assert!(!after.attestations.contains_key(b_namespace));
    assert!(
        after
            .owners
            .values()
            .all(|owners| owners.contains(a_namespace) && !owners.contains(b_namespace))
    );
    assert!(!after.owners.is_empty());
    assert_eq!(after.invocations.len(), 2);
    let a_observation = after
        .invocations
        .iter()
        .find(|held| held.namespace == *a_namespace)
        .unwrap();
    assert!(matches!(
        a_observation.state,
        InvocationState::Completed {
            outcome: precision_journal::PublicationOutcome::Stored { .. }
        }
    ));
    let b_observation = after
        .invocations
        .iter()
        .find(|held| held.namespace == *b_namespace)
        .unwrap();
    assert_eq!(
        b_observation.revision.canonical.get(),
        response.results[1].observed_revision.canonical
    );
    assert_eq!(
        b_observation.revision.derived.get(),
        response.results[1].observed_revision.derived
    );
    let InvocationState::Completed {
        outcome: precision_journal::PublicationOutcome::Stored { revision: stored },
    } = &a_observation.state
    else {
        panic!("A observation must preserve its actual Stored stamp")
    };
    let Some(wire::native_publication_outcome::Outcome::Stored(wire_stored)) =
        a.publication.outcome.as_ref()
    else {
        panic!("A wire publication must retain its original Stored branch")
    };
    for (original, projected) in [
        (
            a_observation.revision,
            response.results[0].observed_revision.as_option().unwrap(),
        ),
        (
            b_observation.revision,
            response.results[1].observed_revision.as_option().unwrap(),
        ),
        (*stored, wire_stored),
    ] {
        assert_eq!(original.canonical.get(), projected.canonical);
        assert_eq!(original.derived.get(), projected.derived);
        assert_eq!(original.incarnation.to_string(), projected.incarnation);
        assert_eq!(original.view.to_string(), projected.view);
    }
    let InvocationState::Refused { cause } = &b_observation.state else {
        panic!("B observation must preserve the typed refusal")
    };
    super::support::assert_original_memory_refusal(cause, b, LOW_MEMORY);
    for (name, rows) in &before_rows {
        assert!(after_rows.contains_key(name));
        if [
            JOURNAL_TABLE,
            ENTITIES_TABLE,
            MANIFEST_TABLE,
            CHECKPOINTS_TABLE,
        ]
        .iter()
        .any(|table| table.as_str() == name)
        {
            assert_eq!(&after_rows[name], rows, "original canonical table {name}");
        }
    }
    let cached = &after_rows[CACHE_RESULTS_TABLE.as_str()];
    let stamps = &after_rows[CACHE_STAMPS_TABLE.as_str()];
    assert_eq!(cached.len(), 1);
    assert_eq!(stamps.len(), 1);
    assert_eq!(cached[0].key(), stamps[0].key());
    assert_ne!(cached[0].value().len(), 0);
    assert_ne!(stamps[0].value().len(), 0);
    let cached_identity =
        precision_project_format::decode_record::<precision_journal::CacheIdentity>(
            cached[0].key(),
        )
        .unwrap();
    assert_eq!(cached_identity, recipes[a_namespace].identity);
    assert_ne!(cached_identity, recipes[b_namespace].identity);
    let original_cached_a = reference_rows[CACHE_RESULTS_TABLE.as_str()]
        .iter()
        .find(|row| row.key() == cached[0].key())
        .unwrap();
    assert_eq!(&cached[0], original_cached_a);
    assert_eq!(
        after_rows,
        journal.with_store_read_for_tests(read_table_rows).unwrap()
    );
    super::support::check_status(&after, &status(&harness).await);
}

#[tokio::test]
async fn original_memory_preserves_full_a_and_refused_b_state_in_protobuf() {
    check_original_memory_state_witness(false, true).await;
}

#[tokio::test]
async fn original_memory_preserves_full_a_and_refused_b_state_in_json() {
    check_original_memory_state_witness(true, true).await;
}

#[tokio::test]
async fn original_fixture_memory_postcall_state_in_protobuf() {
    check_original_memory_state_witness(false, false).await;
}

#[tokio::test]
async fn original_fixture_memory_postcall_state_in_json() {
    check_original_memory_state_witness(true, false).await;
}
