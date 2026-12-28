#[cfg(feature = "fault-injection")]
mod atomicity;

use std::error::Error;

use precision_journal::{
    DerivedAttestationError, DerivedError, JournalError, PendingCause, PublicationOutcome,
    PublicationResources,
};
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner,
};

use crate::common::native_publication::{
    NativeFixture, native_fixture, native_fixture_with_declarations,
};
use crate::common::{Project, status_evidence};

fn publish(
    project: &Project,
    fixture: &NativeFixture,
    run: &ResourceRunOwner,
) -> Result<PublicationOutcome, JournalError> {
    let std::ops::ControlFlow::Continue(snapshot) = project.journal.arbitration_snapshot()? else {
        panic!("snapshot stopped");
    };
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())?;
    let std::ops::ControlFlow::Continue(outcome) = project.journal.publish_namespace_fixture(
        &capability,
        snapshot.revision(),
        fixture.claims.clone(),
        fixture.certificate(&snapshot, &[])?,
        fixture.qualification.clone(),
        &PublicationResources::builder().producer(run).build(),
    )?
    else {
        panic!("publication stopped");
    };
    Ok(outcome)
}

fn attestation_error(failure: &JournalError) -> &DerivedAttestationError {
    let mut cause: &(dyn Error + 'static) = failure;
    loop {
        if let Some(attestation) = cause.downcast_ref::<DerivedAttestationError>() {
            return attestation;
        }
        cause = cause
            .source()
            .unwrap_or_else(|| panic!("missing attestation cause: {failure:?}"));
    }
}

#[test]
fn producing_evidence_is_separate_durable_and_preserved_on_equal_rerun() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let namespace = fixture.recipe.namespace().unwrap();
    let expected = fixture.run.attestation().unwrap();
    assert!(
        expected
            .iter()
            .any(|(bound, _)| bound == ResourceBound::PassTimeBudget)
    );
    assert!(expected.iter().all(|(bound, _)| matches!(
        bound,
        ResourceBound::EntryCount
            | ResourceBound::PassMemory
            | ResourceBound::QueueLength
            | ResourceBound::PassTimeBudget
    )));
    assert_eq!(fixture.recipe.bounds.iter().count(), 0);
    assert!(matches!(
        publish(&project, &fixture, &fixture.run).unwrap(),
        PublicationOutcome::Stored { .. }
    ));
    let before = status_evidence(&project.journal);
    assert_eq!(before.attestations()[&namespace], expected);
    let rerun = native_fixture(&[0xc3]);
    assert_eq!(rerun.recipe, fixture.recipe);
    assert_eq!(rerun.claims, fixture.claims);
    assert_eq!(rerun.qualification, fixture.qualification);
    assert_eq!(rerun.run.attestation().unwrap(), expected);
    assert_eq!(
        publish(&project, &rerun, &rerun.run).unwrap(),
        PublicationOutcome::Unchanged {
            revision: before.analysis.revision
        }
    );
    assert_eq!(rerun.run.attestation().unwrap(), expected);
    assert_eq!(
        status_evidence(&project.journal).attestations()[&namespace],
        expected
    );
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    project
        .journal
        .producer_pending(
            &capability,
            before.analysis.revision,
            PendingCause::Invoking,
        )
        .unwrap()
        .continue_value()
        .expect("producer transition completed");
    assert!(matches!(
        publish(&project, &rerun, &rerun.run).unwrap(),
        PublicationOutcome::Stored { .. }
    ));
    let after = status_evidence(&project.journal);
    assert_ne!(after.analysis.revision, before.analysis.revision);
    assert_eq!(after.attestations()[&namespace], expected);
    let project = project.reopened();
    assert_eq!(
        status_evidence(&project.journal).attestations()[&namespace],
        expected
    );
}

#[test]
fn caught_producer_and_enclosing_refusals_leave_catalog_and_evidence_unchanged() {
    for enclosing_failure in [false, true] {
        let project = Project::new();
        let fixture = native_fixture(&[0xc3]);
        publish(&project, &fixture, &fixture.run).unwrap();
        let before = status_evidence(&project.journal);
        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let mut declarations = BoundDeclarations::default();
        declarations.declare(ResourceBound::PassMemory, BoundRole::Attestation);
        let stopped = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let resources = stopped.resources();
        let original = resources.check(ResourceBound::PassMemory, 1).unwrap_err();
        let producer = if enclosing_failure {
            &fixture.run
        } else {
            &stopped
        };
        let capability = project
            .journal
            .register_native_producer(fixture.recipe.clone())
            .unwrap();
        let failure = project
            .journal
            .publish_namespace_fixture(
                &capability,
                before.analysis.revision,
                fixture.claims.clone(),
                fixture
                    .certificate(
                        &project
                            .journal
                            .arbitration_snapshot()
                            .unwrap()
                            .continue_value()
                            .expect("snapshot must complete"),
                        &[],
                    )
                    .unwrap(),
                fixture.qualification.clone(),
                &PublicationResources::builder()
                    .producer(producer)
                    .maybe_enclosing(enclosing_failure.then_some(&resources))
                    .build(),
            )
            .unwrap_err();
        assert!(matches!((original, failure),
            (precision_resource_bounds::ResourceRunError::Resource(expected), JournalError::Derived(DerivedError::Bound(actual))) if expected == actual));
        let after = status_evidence(&project.journal);
        assert_eq!(after.namespaces, before.namespaces);
        assert_eq!(after.attestations(), before.attestations());
    }
}

#[test]
fn producer_identity_mismatch_refuses_before_first_namespace_or_attestation() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let mut declarations = BoundDeclarations::default();
    declarations.declare(ResourceBound::DeclaredStructureSize, BoundRole::Identity);
    declarations.declare(ResourceBound::PassMemory, BoundRole::Attestation);
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let bounds = ResourceBounds::default();
    let parent = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = precision_pass_host::PassContext::builder()
        .resources(parent.resources())
        .deadline(precision_pass_host::Deadline::starting_now(
            bounds.pass_time_budget(),
        ))
        .build();
    let (wrong, _) = context.producer_scope(&bounds, &declarations).unwrap();
    let before = status_evidence(&project.journal);
    let failure = publish(&project, &fixture, &wrong).unwrap_err();
    assert!(
        matches!(attestation_error(&failure), DerivedAttestationError::IdentityMismatch { namespace, expected, actual }
        if *namespace == fixture.recipe.namespace().unwrap() && expected == &fixture.recipe.bounds && actual == &wrong.resources().identity_bounds())
    );
    let after = status_evidence(&project.journal);
    assert_eq!(after.namespaces, before.namespaces);
    assert_eq!(after.attestations(), before.attestations());
}

#[test]
fn an_original_deadline_expiring_after_the_last_checkpoint_refuses_publication() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    let clock = std::sync::Arc::new(precision_clock::ManualClock::new());
    let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    let declarations = [
        (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        (ResourceBound::PassMemory, BoundRole::Attestation),
    ]
    .into_iter()
    .collect();
    let enclosing = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = precision_pass_host::PassContext::builder()
        .resources(enclosing.resources())
        .deadline(precision_pass_host::Deadline::starting_with(
            clock.clone(),
            bounds.pass_time_budget(),
        ))
        .build();
    context.checkpoint().unwrap();
    let mut producer_declarations = precision_pass_host::PassBudget::resource_declarations();
    producer_declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let (producer, _) = context
        .producer_scope(&ResourceBounds::default(), &producer_declarations)
        .unwrap();
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let before = status_evidence(&project.journal);
    clock.advance(std::time::Duration::from_millis(100));
    let failure = project
        .journal
        .publish_namespace_fixture(
            &capability,
            before.analysis.revision,
            fixture.claims.clone(),
            fixture
                .certificate(
                    &project
                        .journal
                        .arbitration_snapshot()
                        .unwrap()
                        .continue_value()
                        .expect("snapshot must complete"),
                    &[],
                )
                .unwrap(),
            fixture.qualification.clone(),
            &PublicationResources::builder()
                .producer(&producer)
                .enclosing_context(&context)
                .build(),
        )
        .unwrap_err();
    assert!(
        matches!(
            failure,
            JournalError::Derived(DerivedError::Graph(
                precision_pass_host::PassStop::DeadlineReached
            ))
        ),
        "original deadline refusal: {failure:?}"
    );
    let after = status_evidence(&project.journal);
    assert_eq!(after.namespaces, before.namespaces);
    assert_eq!(after.attestations(), before.attestations());
}

#[derive(Debug)]
enum ReopenCause {
    Isolated(precision_journal::IsolationCause),
    Refused(Box<JournalError>),
}

impl std::ops::Deref for ReopenCause {
    type Target = JournalError;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Isolated(source) => source,
            Self::Refused(source) => source,
        }
    }
}

fn tamper_and_refuse_reopen(project: Project, key: &[u8], value: Option<&[u8]>) -> ReopenCause {
    tamper_and_refuse_reopen_under(project, key, value, ResourceBounds::default())
}

fn tamper_and_isolate_reopen(project: Project, key: &[u8], value: Option<&[u8]>) -> ReopenCause {
    tamper_in_table_and_inspect_reopen(
        project,
        "derived-attestations-g1",
        key,
        value,
        ResourceBounds::default(),
        true,
    )
}

fn tamper_and_refuse_reopen_under(
    project: Project,
    key: &[u8],
    value: Option<&[u8]>,
    bounds: ResourceBounds,
) -> ReopenCause {
    tamper_in_table_and_inspect_reopen(
        project,
        "derived-attestations-g1",
        key,
        value,
        bounds,
        false,
    )
}

fn tamper_in_table_and_inspect_reopen(
    project: Project,
    table: &str,
    key: &[u8],
    value: Option<&[u8]>,
    bounds: ResourceBounds,
    expect_isolation: bool,
) -> ReopenCause {
    use precision_store::{Store, StoreWriter, TableName};
    use precision_store_redb::RedbStore;

    let orphan_edition = precision_binary_model::InputIdentity::of_content(b"orphan-edition");
    let mut digest = *orphan_edition.digest();
    let existing_namespace = if key.len() == digest.len() {
        digest.copy_from_slice(key);
        let namespace = precision_claims::NamespaceId::new(
            precision_binary_model::InputIdentity::from_digest(digest),
        );
        status_evidence(&project.journal)
            .namespaces
            .contains_key(&namespace)
            .then_some(namespace)
    } else {
        None
    };
    let Project { directory, journal } = project;
    drop(journal);
    let path = Project::store_path(&directory);
    let store = RedbStore::open(&path).unwrap();
    let mut writer = store.write().unwrap();
    let table = TableName::new(table).unwrap();
    let source_key =
        producing_attestation_key(&writer, key, &orphan_edition, existing_namespace.is_some());
    match value {
        Some(bytes) => writer.put(table, &source_key, bytes).unwrap(),
        None => writer.delete(table, &source_key).unwrap(),
    }
    writer.commit().unwrap();
    let before = retained_rows(&store);
    drop(store);
    let opened =
        crate::common::open_journal(RedbStore::open(&path).unwrap(), directory.path(), bounds);
    match (expect_isolation, existing_namespace, opened) {
        (true, Some(namespace), Ok(std::ops::ControlFlow::Continue(journal))) => {
            let isolations = journal.family_isolations();
            assert_eq!(isolations.len(), 1);
            assert_eq!(isolations[0].fenced.len(), 1);
            assert_eq!(isolations[0].fenced[0].namespace, namespace);
            assert_eq!(isolations[0].advance.withdrawn, vec![namespace]);
            assert!(
                !status_evidence(&journal)
                    .namespaces
                    .contains_key(&namespace)
            );
            let cause = isolations[0].cause.clone();
            drop(journal);
            let after = retained_rows(&RedbStore::open(&path).unwrap());
            for (table, rows) in before.iter().filter(|(table, _)| table.ends_with("-g1")) {
                assert_eq!(
                    after.get(table),
                    Some(rows),
                    "fenced family changed: {table}"
                );
            }
            ReopenCause::Isolated(cause)
        }
        (true, None, Ok(std::ops::ControlFlow::Continue(journal))) => {
            let isolations = journal.family_isolations();
            assert_eq!(isolations.len(), 1);
            assert_eq!(isolations[0].faults.len(), 1);
            assert_eq!(
                isolations[0].faults[0].site,
                precision_journal::FamilyFaultSite::AttestationKey
            );
            assert_eq!(isolations[0].faults[0].rows, 1);
            assert_eq!(isolations[0].advance.sealed.len(), 1);
            assert_eq!(isolations[0].advance.sealed[0].get(), 1);
            let cause = isolations[0].cause.clone();
            drop(journal);
            let after = retained_rows(&RedbStore::open(&path).unwrap());
            for (table, rows) in before.iter().filter(|(table, _)| table.ends_with("-g1")) {
                assert_eq!(
                    after.get(table),
                    Some(rows),
                    "sealed family changed: {table}"
                );
            }
            ReopenCause::Isolated(cause)
        }
        (false, _, Err(failure)) => {
            assert_eq!(retained_rows(&RedbStore::open(&path).unwrap()), before);
            ReopenCause::Refused(Box::new(failure))
        }
        (_, _, other) => panic!("unexpected corruption admission: {other:?}"),
    }
}

fn producing_attestation_key(
    writer: &impl precision_store::StoreRead,
    key: &[u8],
    orphan_edition: &precision_binary_model::InputIdentity,
    existing_namespace: bool,
) -> Vec<u8> {
    use precision_store::TableName;
    const UNIQUE_AND_NEXT: usize = 2;
    if key.len() == orphan_edition.digest().len() {
        let original = TableName::new("derived-attestations-g1").unwrap();
        let matches = writer.scan_from(original, key, UNIQUE_AND_NEXT).unwrap();
        let matching: Vec<_> = matches
            .into_iter()
            .filter(|row| row.key().starts_with(key))
            .collect();
        assert!(
            matching.len() <= 1,
            "fixture must identify one producing attestation"
        );
        assert!(
            !existing_namespace || !matching.is_empty(),
            "existing namespace must have its producing attestation"
        );
        matching.into_iter().next().map_or_else(
            || {
                let mut orphan = key.to_vec();
                orphan.extend_from_slice(orphan_edition.digest());
                orphan
            },
            |row| row.into_parts().0,
        )
    } else {
        key.to_vec()
    }
}

fn retained_rows(
    store: &precision_store_redb::RedbStore,
) -> std::collections::BTreeMap<String, Vec<precision_store::KeyValue>> {
    precision_fixtures::all_table_rows(store)
}

fn opening_refusal_under(
    project: Project,
    bounds: ResourceBounds,
    attestation_table: &str,
) -> JournalError {
    use precision_store::{Store, StoreWriter, TableName};
    use precision_store_redb::RedbStore;
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    // Both inputs must expose the same table metadata. The only comparison is the effect of the orphan value.
    let mut writer = store.write().unwrap();
    let table = TableName::new(attestation_table).unwrap();
    writer
        .put(table, b"unused fixture key", b"unused fixture value")
        .unwrap();
    writer.delete(table, b"unused fixture key").unwrap();
    writer.commit().unwrap();
    crate::common::open_journal(store, directory.path(), bounds).unwrap_err()
}

#[test]
fn missing_producing_evidence_isolates_the_namespace_and_preserves_its_rows() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    publish(&project, &fixture, &fixture.run).unwrap();
    let namespace = fixture.recipe.namespace().unwrap();
    let failure = tamper_and_isolate_reopen(project, namespace.identity().digest(), None);
    assert!(
        matches!(attestation_error(&failure), DerivedAttestationError::Missing { namespace: found } if *found == namespace)
    );
}

#[test]
fn malformed_producing_evidence_isolates_with_its_original_grammar_cause() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    publish(&project, &fixture, &fixture.run).unwrap();
    let namespace = fixture.recipe.namespace().unwrap();
    let failure = tamper_and_isolate_reopen(project, namespace.identity().digest(), Some(b"{"));
    assert!(
        matches!(&*failure, JournalError::Derived(DerivedError::StoredAttestationSyntax(syntax)) if matches!(syntax.original(),
            precision_project_format::StoredRootError::Source {
                source: precision_project_format::SourceError::Grammar(
                    precision_project_format::GrammarError {
                        offset: 1,
                        expected: precision_project_format::Expectation::KeyOrObjectEnd,
                        found: precision_project_format::SourceKind::End,
                    }
                ),
            }
        ))
    );
}

#[test]
fn noncanonical_producing_evidence_is_isolated_without_normalization() {
    let project = Project::new();
    let fixture = native_fixture(&[0xc3]);
    publish(&project, &fixture, &fixture.run).unwrap();
    let namespace = fixture.recipe.namespace().unwrap();
    let failure = tamper_and_isolate_reopen(project, namespace.identity().digest(), Some(b"{} "));
    assert!(matches!(
        &*failure,
        JournalError::Derived(DerivedError::NonCanonical)
    ));
}

#[test]
fn orphan_evidence_is_refused_even_when_the_catalog_is_empty() {
    let project = Project::new();
    let namespace = precision_claims::NamespaceId::new(
        precision_binary_model::InputIdentity::of_content(b"orphan-resource-evidence"),
    );
    let failure = tamper_and_refuse_reopen(project, namespace.identity().digest(), Some(b"{}"));
    assert!(matches!(&*failure, JournalError::NamespaceRouteMissing));
}

#[test]
fn an_oversized_orphan_attestation_keeps_its_ownership_refusal() {
    let namespace = precision_claims::NamespaceId::new(
        precision_binary_model::InputIdentity::of_content(b"oversized-orphan-attestation"),
    );
    let fixture = native_fixture(&[0xc3]);
    let value =
        precision_project_format::encode_identity(&fixture.run.attestation().unwrap()).unwrap();
    let digest_bytes = namespace.identity().digest().len();
    let limit = u64::try_from(digest_bytes + digest_bytes + value.len() - 1).unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let baseline = opening_refusal_under(Project::new(), bounds, "derived-attestations-g1");
    let failure = tamper_and_refuse_reopen_under(
        Project::new(),
        namespace.identity().digest(),
        Some(&value),
        bounds,
    );
    assert!(
        matches!((&baseline, &*failure),
        (JournalError::Derived(DerivedError::Bound(expected)), JournalError::Derived(DerivedError::Bound(actual)))
        if expected == actual && matches!(actual, precision_resource_bounds::ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit: actual_limit, ..
        } if *actual_limit == limit)),
        "baseline {baseline:?}, tampered store {failure:?}"
    );
    let raised =
        tamper_and_refuse_reopen(Project::new(), namespace.identity().digest(), Some(&value));
    assert!(matches!(&*raised, JournalError::NamespaceRouteMissing));
}

#[test]
fn an_oversized_attestation_in_another_active_family_keeps_its_route_refusal() {
    let prepare = || {
        let project = Project::new();
        let fixture = native_fixture(&[0xc3]);
        publish(&project, &fixture, &fixture.run).unwrap();
        project
            .journal
            .advance_family_generation(
                project
                    .journal
                    .analysis_summary()
                    .unwrap()
                    .continue_value()
                    .expect("summary must complete")
                    .revision,
                &[],
            )
            .unwrap()
            .continue_value()
            .expect("generation advance must complete");
        (project, fixture)
    };
    let (project, fixture) = prepare();
    let namespace = fixture.recipe.namespace().unwrap();
    let value =
        precision_project_format::encode_identity(&fixture.run.attestation().unwrap()).unwrap();
    let digest_bytes = namespace.identity().digest().len();
    let limit = u64::try_from(digest_bytes + digest_bytes + value.len() - 1).unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
    let (baseline_project, _) = prepare();
    let baseline = opening_refusal_under(baseline_project, bounds, "derived-attestations-g2");
    let failure = tamper_in_table_and_inspect_reopen(
        project,
        "derived-attestations-g2",
        namespace.identity().digest(),
        Some(&value),
        bounds,
        false,
    );
    assert!(
        matches!((&baseline, &*failure),
        (JournalError::Derived(DerivedError::Bound(expected)), JournalError::Derived(DerivedError::Bound(actual)))
        if expected == actual && matches!(actual, precision_resource_bounds::ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit: actual_limit, ..
        } if *actual_limit == limit)),
        "baseline {baseline:?}, tampered store {failure:?}"
    );
    let (raised_project, raised_fixture) = prepare();
    assert_eq!(raised_fixture.recipe.namespace().unwrap(), namespace);
    let raised = tamper_in_table_and_inspect_reopen(
        raised_project,
        "derived-attestations-g2",
        namespace.identity().digest(),
        Some(&value),
        ResourceBounds::default(),
        false,
    );
    assert!(
        matches!(
            &*raised,
            JournalError::Derived(DerivedError::RowOutsideRoute {
                namespace: found, found: 2, routed: 1,
            }) if *found == namespace
        ),
        "wrong-family refusal: {raised:?}"
    );
}

#[test]
fn malformed_evidence_key_refuses_with_a_source_cause() {
    let failure = tamper_and_isolate_reopen(Project::new(), b"short", Some(b"{}"));
    let JournalError::Derived(DerivedError::StoredRow(_)) = &*failure else {
        panic!("the malformed physical source key must retain its cause: {failure:?}");
    };
    assert!(failure.source().and_then(Error::source).is_some());
}

#[test]
fn substituted_attestation_is_isolated_without_rewriting_its_family() {
    let bounds = ResourceBounds::default();
    let mut declarations = precision_pass_host::PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    declarations.declare(ResourceBound::DeclaredStructureSize, BoundRole::Identity);
    let fixture = native_fixture_with_declarations(
        &[0xc3],
        &std::collections::BTreeSet::new(),
        &bounds,
        &declarations,
    );
    let project = Project::new();
    publish(&project, &fixture, &fixture.run).unwrap();
    let namespace = fixture.recipe.namespace().unwrap();
    let mut value = serde_json::to_value(fixture.run.attestation().unwrap()).unwrap();
    value[ResourceBound::DeclaredStructureSize.name()] = serde_json::Value::String(
        bounds
            .limit(ResourceBound::DeclaredStructureSize)
            .to_string(),
    );
    let overlap: precision_resource_bounds::RunAttestation = serde_json::from_value(value).unwrap();
    let encoded = precision_project_format::encode_identity(&overlap).unwrap();
    let failure = tamper_and_isolate_reopen(project, namespace.identity().digest(), Some(&encoded));
    let JournalError::Derived(DerivedError::StoredRow(_)) = &*failure else {
        panic!("the changed producing attestation must retain its source cause: {failure:?}");
    };
    assert!(failure.source().and_then(Error::source).is_some());
}

#[test]
fn journal_admission_rolls_back_new_attestation_and_catalog_together() {
    let project = Project::with_bounds(ResourceBounds::builder().derived_cache_count(0).build());
    let fixture = native_fixture(&[0xc3]);
    let before = status_evidence(&project.journal);
    let failure = publish(&project, &fixture, &fixture.run).unwrap_err();
    assert!(matches!(
        failure,
        JournalError::Derived(DerivedError::CatalogOverLimit(
            precision_journal::CatalogRefusal {
                figure: precision_journal::CatalogFigure::Namespaces,
                configured_limit: 0,
                ceiling: 0,
                before: 0,
                attempted: 1,
            }
        ))
    ));
    let project = project.reopened();
    let after = status_evidence(&project.journal);
    assert_eq!(after.namespaces, before.namespaces);
    assert_eq!(after.analysis.revision, before.analysis.revision);
    assert_eq!(after.attestations(), before.attestations());
}
