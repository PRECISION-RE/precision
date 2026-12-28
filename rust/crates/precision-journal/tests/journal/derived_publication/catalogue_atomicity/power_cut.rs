//! Every simulated cut recovers exactly one complete catalogue state.

use precision_claims::NamespaceId;
use precision_fixtures::all_table_rows;
use precision_journal::{
    AnalysisRevision, FamilyGeneration, JournalError, PendingCause, PublicationOutcome,
};
use precision_store_redb::{PowerCutDisk, SurvivalPolicy};

use super::super::counting_store::{CLAIM_KIND_TAG, NAMESPACE_DIGEST_LENGTH};
use super::super::support::only_production_key;
use super::{publish, publish_at, state, token};
use crate::common::native_publication::{NativeFixture, native_fixture};
use crate::common::{Project, journal_on_power_cut_disk};

/// Records the invoking cause at `expected`; `Ok(true)` when the journal answers that the view moved.
fn pend_at(
    project: &Project,
    fixture: &NativeFixture,
    expected: AnalysisRevision,
) -> Result<bool, JournalError> {
    let capability = project
        .journal
        .register_native_producer(fixture.recipe.clone())?;
    project
        .journal
        .producer_pending(&capability, expected, PendingCause::Invoking)
        .map(|outcome| match outcome {
            std::ops::ControlFlow::Continue(outcome) => {
                matches!(outcome, PublicationOutcome::Stale { .. })
            }
            std::ops::ControlFlow::Break(()) => panic!("pending publication stopped"),
        })
}

/// Advances the family generation at `expected`; `Ok(true)` when the journal refuses because the view moved.
fn advance_at(
    project: &Project,
    expected: AnalysisRevision,
    seal: &[FamilyGeneration],
) -> Result<bool, JournalError> {
    match project.journal.advance_family_generation(expected, seal) {
        Ok(std::ops::ControlFlow::Continue(_)) => Ok(false),
        Ok(std::ops::ControlFlow::Break(())) => panic!("generation advance stopped"),
        Err(JournalError::FamilyGenerationViewChanged(_)) => Ok(true),
        Err(other) => Err(other),
    }
}

fn on(disk: &PowerCutDisk) -> Project {
    let directory = tempfile::tempdir().unwrap();
    Project {
        journal: journal_on_power_cut_disk(disk, &directory),
        directory,
    }
}

/// The kind of answer an interrupted write gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    /// The journal acknowledged the write.
    Acknowledged,
    /// The journal answered `CommitUncertain`: the commit may or may not have reached the disk.
    Uncertain,
    /// Any other refusal, which must leave the state as it was.
    Refused,
}

fn answer(outcome: &Result<bool, JournalError>) -> Answer {
    match outcome {
        Ok(_) => Answer::Acknowledged,
        Err(JournalError::CommitUncertain { .. }) => Answer::Uncertain,
        Err(_) => Answer::Refused,
    }
}

/// Retries `act` with the token read before the write on the recovered `project`: the recovered root names whether the
/// commit `committed`, the retry is answered as moved exactly then, and the write ends applied exactly once.
fn retry_after_uncertain(
    project: &Project,
    expected: AnalysisRevision,
    committed: bool,
    after: &str,
    act: &impl Fn(&Project, AnalysisRevision) -> Result<bool, JournalError>,
    at: &str,
) {
    assert_eq!(
        token(project) != expected,
        committed,
        "{at}: the recovered root names whether the commit landed"
    );
    let stale = act(project, expected).expect("the retry is answered");
    assert_eq!(
        stale, committed,
        "{at}: the retry is Stale exactly when the commit landed"
    );
    assert_eq!(
        state(project),
        after,
        "{at}: the write is applied exactly once"
    );
}

/// Runs `act` on the state `prepare` leaves, cut at every storage operation under every survival policy, and checks
/// that each recovered journal opens and reports the state before `act` or the state after it:
///
/// - an acknowledged write is durable, and a refusal other than `CommitUncertain` leaves the state before;
/// - a retained state after is only ever the answer of an acknowledged or an uncertain commit;
/// - some cut makes the commit uncertain;
/// - when `retried`, an uncertain commit is retried after the reopen with the token read before the write: the journal
///   answers `Stale` when the commit reached the disk and writes when it did not, so the state after is reached once.
fn every_cut_is_whole(
    prepare: impl Fn(&Project),
    act: impl Fn(&Project, AnalysisRevision) -> Result<bool, JournalError>,
    retried: bool,
) {
    let base = PowerCutDisk::new();
    let project = on(&base);
    prepare(&project);
    let before = state(&project);
    let expected = token(&project);
    drop(project);
    let image = base.surviving_image(SurvivalPolicy::SyncedOnly);

    let counting = PowerCutDisk::from_image(image.clone());
    let project = on(&counting);
    assert_eq!(state(&project), before);
    let started = counting.operations();
    act(&project, expected).unwrap();
    let operations = counting.operations() - started;
    let after = state(&project);
    assert_ne!(before, after, "the write changes the catalogue");
    assert!(operations > 0);
    drop(project);

    let mut uncertain = 0;
    let (mut retried_after_commit, mut retried_after_loss) = (0, 0);
    for cut in 0..=operations {
        for policy in [
            SurvivalPolicy::SyncedOnly,
            SurvivalPolicy::Everything,
            SurvivalPolicy::AlternatingUnsynced,
        ] {
            let disk = PowerCutDisk::from_image(image.clone());
            let project = on(&disk);
            disk.cut_power_at_operation(disk.operations() + cut);
            let outcome = act(&project, expected);
            let kind = answer(&outcome);
            if disk.lost_power() {
                assert_ne!(
                    kind,
                    Answer::Acknowledged,
                    "cut {cut}: the interruption is visible"
                );
            }
            let Project { directory, journal } = project;
            drop(journal);
            let recovered = PowerCutDisk::from_image(disk.surviving_image(policy));
            let project = Project {
                journal: journal_on_power_cut_disk(&recovered, &directory),
                directory,
            };
            let retained = state(&project);
            assert!(
                retained == before || retained == after,
                "cut {cut}, {policy:?}: one complete state, not {retained}"
            );
            match kind {
                Answer::Acknowledged if policy == SurvivalPolicy::SyncedOnly => {
                    assert_eq!(
                        retained, after,
                        "cut {cut}: an acknowledged write is durable"
                    );
                }
                Answer::Refused => assert_eq!(
                    retained, before,
                    "cut {cut}, {policy:?}: a refusal that is not CommitUncertain leaves the state before: {outcome:?}"
                ),
                Answer::Uncertain => uncertain += 1,
                Answer::Acknowledged => {}
            }
            if retained == after && kind != Answer::Acknowledged {
                assert_eq!(
                    kind,
                    Answer::Uncertain,
                    "cut {cut}, {policy:?}: a write that reached the disk and was not acknowledged is uncertain: {outcome:?}"
                );
            }
            if retried && kind == Answer::Uncertain {
                let committed = retained == after;
                if committed {
                    retried_after_commit += 1;
                } else {
                    retried_after_loss += 1;
                }
                retry_after_uncertain(
                    &project,
                    expected,
                    committed,
                    &after,
                    &act,
                    &format!("cut {cut}, {policy:?}"),
                );
            }
        }
    }
    assert!(uncertain > 0, "some cut makes the commit uncertain");
    if retried {
        assert!(
            retried_after_commit > 0 && retried_after_loss > 0,
            "both uncertain legs ran: the commit landed {retried_after_commit} times, was lost {retried_after_loss} times"
        );
    }
}

#[test]
fn a_publication_that_adds_a_namespace_is_whole_at_every_cut() {
    let first = native_fixture(&[0xc3]);
    let second = native_fixture(&[0x90, 0xc3]);
    every_cut_is_whole(
        |project| publish(project, &first).unwrap(),
        |project, expected| publish_at(project, &second, expected),
        true,
    );
}

#[test]
fn a_required_state_change_is_whole_at_every_cut() {
    let fixture = native_fixture(&[0xc3]);
    every_cut_is_whole(
        |project| publish(project, &fixture).unwrap(),
        |project, expected| pend_at(project, &fixture, expected),
        true,
    );
}

#[test]
fn a_family_transition_is_whole_at_every_cut() {
    let fixture = native_fixture(&[0xc3]);
    every_cut_is_whole(
        |project| publish(project, &fixture).unwrap(),
        |project, expected| advance_at(project, expected, &[FamilyGeneration::FIRST]),
        false,
    );
}

/// One complete immutable production with an extra item keyed to that production.
fn damaged_image() -> (tempfile::TempDir, Vec<u8>, NamespaceId) {
    use precision_store::{Store as _, StoreWriter as _, TableName};
    use precision_store_redb::RedbStore;

    let base = PowerCutDisk::new();
    let project = on(&base);
    let fixture = native_fixture(&[0xc3]);
    let namespace = fixture.recipe.namespace().unwrap();
    publish(&project, &fixture).unwrap();
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open_with_backend(base.backend()).unwrap();
    let mut key = only_production_key(&store.read().unwrap(), namespace.identity().digest());
    key.push(CLAIM_KIND_TAG);
    key.extend_from_slice(&[0xab; NAMESPACE_DIGEST_LENGTH]);
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new("derived-items-g1").unwrap(), &key, b"{}")
        .unwrap();
    writer.commit().unwrap();
    (
        directory,
        base.surviving_image(SurvivalPolicy::SyncedOnly),
        namespace,
    )
}

/// Expects one fence with the physical rows `namespace` had, and one record of its lost baseline.
fn assert_durable_fence(
    before: &std::collections::BTreeMap<String, Vec<precision_store::KeyValue>>,
    expected: &std::collections::BTreeMap<String, Vec<precision_store::KeyValue>>,
    namespace: NamespaceId,
) {
    for (name, rows) in before.iter().filter(|(name, _)| name.ends_with("-g1")) {
        assert_eq!(
            &expected[name], rows,
            "fenced family table {name} is preserved"
        );
    }
    let state = &expected["state"];
    let durable: Vec<_> = state
        .iter()
        .filter(|row| row.key().starts_with(b"namespace-fence/"))
        .collect();
    let losses: Vec<_> = state
        .iter()
        .filter(|row| row.key().starts_with(b"baseline-unavailable/"))
        .collect();
    let [fence] = durable.as_slice() else {
        panic!("expected one durable fence");
    };
    let [loss] = losses.as_slice() else {
        panic!("expected one durable baseline loss");
    };
    let generation = FamilyGeneration::FIRST.get().to_be_bytes();
    let identity = namespace.identity();
    let digest = identity.digest();
    assert_eq!(
        fence.key(),
        [b"namespace-fence/".as_slice(), digest, &generation].concat()
    );
    let header_bytes = before["derived-namespaces-g1"]
        .iter()
        .map(|row| (row.key().len() + row.value().len()) as u64)
        .sum::<u64>();
    let mut fence_value = vec![1];
    fence_value.extend_from_slice(&generation);
    fence_value.extend_from_slice(&header_bytes.to_be_bytes());
    for table in [
        "derived-items-g1",
        "derived-owners-g1",
        "derived-elements-g1",
    ] {
        let count = before.get(table).map_or(0, Vec::len) as u64;
        fence_value.extend_from_slice(&count.to_be_bytes());
    }
    assert_eq!(
        fence.value(),
        fence_value,
        "the fence records the preserved physical rows"
    );
    assert_eq!(
        loss.key(),
        [b"baseline-unavailable/".as_slice(), digest].concat()
    );
    assert_eq!(
        loss.value(),
        [&[1, 3][..], &generation].concat(),
        "NamespaceFenced in G1"
    );
    assert_eq!(
        state
            .iter()
            .filter(|row| row.key().starts_with(b"family-descriptor/"))
            .count(),
        2
    );
}

#[test]
fn an_isolation_cut_at_every_operation_is_recovered_by_reopening_once() {
    use precision_store_redb::RedbStore;

    let (directory, image, namespace) = damaged_image();
    let before = {
        let disk = PowerCutDisk::from_image(image.clone());
        all_table_rows(&RedbStore::open_with_backend(disk.backend()).unwrap())
    };

    let counting = PowerCutDisk::from_image(image.clone());
    let started = counting.operations();
    let isolated = crate::common::open_journal(
        RedbStore::open_with_backend(counting.backend()).unwrap(),
        directory.path(),
        precision_resource_bounds::ResourceBounds::default(),
    )
    .unwrap()
    .continue_value()
    .expect("open completed");
    let reports = isolated.family_isolations();
    assert_isolation_fence(&reports, namespace);
    let operations = counting.operations() - started;
    drop(isolated);
    let expected = all_table_rows(&RedbStore::open_with_backend(counting.backend()).unwrap());
    assert_durable_fence(&before, &expected, namespace);

    let (mut uncertain_before, mut uncertain_after) = (0, 0);
    for cut in 0..=operations {
        for policy in [
            SurvivalPolicy::SyncedOnly,
            SurvivalPolicy::Everything,
            SurvivalPolicy::AlternatingUnsynced,
        ] {
            let disk = PowerCutDisk::from_image(image.clone());
            disk.cut_power_at_operation(disk.operations() + cut);
            let attempt = RedbStore::open_with_backend(disk.backend()).map(|store| {
                crate::common::open_journal(
                    store,
                    directory.path(),
                    precision_resource_bounds::ResourceBounds::default(),
                )
            });
            let answer = match &attempt {
                Ok(Ok(std::ops::ControlFlow::Continue(_))) => Answer::Acknowledged,
                Ok(Err(JournalError::CommitUncertain { .. })) => Answer::Uncertain,
                _ => Answer::Refused,
            };
            if disk.lost_power() {
                assert_ne!(
                    answer,
                    Answer::Acknowledged,
                    "cut {cut}: the interruption is visible"
                );
            }
            drop(attempt);
            let recovered = PowerCutDisk::from_image(disk.surviving_image(policy));
            let reopened_store = RedbStore::open_with_backend(recovered.backend()).unwrap();
            let retained = all_table_rows(&reopened_store);
            let committed = retained == expected;
            assert!(
                retained == before || committed,
                "cut {cut}, {policy:?}: a partial isolation survived"
            );
            match answer {
                Answer::Acknowledged => assert!(
                    committed,
                    "cut {cut}, {policy:?}: acknowledged isolation is durable"
                ),
                Answer::Refused => assert!(
                    !committed,
                    "cut {cut}, {policy:?}: a retained error is CommitUncertain"
                ),
                Answer::Uncertain if committed => uncertain_after += 1,
                Answer::Uncertain => uncertain_before += 1,
            }
            let reopened = crate::common::open_journal(
                reopened_store,
                directory.path(),
                precision_resource_bounds::ResourceBounds::default(),
            )
            .unwrap_or_else(|error| {
                panic!("cut {cut}, {policy:?}: the reopen recovers the isolation: {error:?}")
            })
            .continue_value()
            .expect("open completed");
            assert_eq!(
                reopened.family_isolations().len(),
                usize::from(!committed),
                "cut {cut}, {policy:?}: recovery writes exactly when the original isolation was lost"
            );
            drop(reopened);

            let rows = all_table_rows(&RedbStore::open_with_backend(recovered.backend()).unwrap());
            assert_eq!(
                rows, expected,
                "cut {cut}, {policy:?}: the reopen reaches the exact uninterrupted table image"
            );
        }
    }
    assert!(uncertain_before > 0 && uncertain_after > 0);
    eprintln!(
        "isolation_cuts={operations} survival_policies=3 uncertain_before={uncertain_before} uncertain_after={uncertain_after}"
    );
}

fn assert_isolation_fence(reports: &[precision_journal::FamilyIsolation], namespace: NamespaceId) {
    let [report] = reports else {
        panic!("expected one namespace isolation");
    };
    assert_eq!(report.faults, [] as [precision_journal::FamilyFault; 0]);
    let [fenced] = report.fenced.as_slice() else {
        panic!("expected one namespace fence");
    };
    assert_eq!(fenced.namespace, namespace);
    assert_eq!(fenced.generation, FamilyGeneration::FIRST);
    assert_eq!(
        report.advance.sealed,
        [] as [precision_journal::FamilyGeneration; 0]
    );
    assert_eq!(report.advance.opened.get(), 2);
    assert_eq!(report.advance.withdrawn, [namespace]);
}

#[test]
fn an_advance_retried_with_its_pre_write_revision_after_an_uncertain_commit_opens_one_generation() {
    let fixture = native_fixture(&[0xc3]);
    every_cut_is_whole(
        |project| publish(project, &fixture).unwrap(),
        |project, expected| advance_at(project, expected, &[]),
        true,
    );
}
