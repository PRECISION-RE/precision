mod timed_store;
mod timed_writer;

use super::support::{counting_parts, store_path};
use crate::support::{Workspace, human};
use precision_clock::{Clock, ManualClock};
use precision_journal::{DerivedError, JournalError};
use precision_operations::{OperationError, Operations, OperationsConfig};
use precision_pass_host::PassStop;
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreRead};
use precision_store_redb::RedbStore;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::GixVersionControl;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use timed_store::TimedStore;

fn timed_operations(
    workspace: &Workspace,
    clock: &Arc<ManualClock>,
    delayed: &Arc<AtomicBool>,
    during_acquisition: bool,
) -> Operations<TimedStore, GixVersionControl> {
    std::fs::create_dir_all(store_path(workspace).parent().unwrap()).unwrap();
    let store = TimedStore {
        inner: RedbStore::open(&store_path(workspace)).unwrap(),
        clock: Arc::clone(clock),
        delayed: Arc::clone(delayed),
        during_acquisition,
    };
    let options = OpenOptions::builder()
        .create(true)
        .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
        .clock(Arc::clone(clock) as Arc<dyn Clock>)
        .build();
    let authority = OpenAuthority::new(&options)
        .unwrap()
        .continue_value()
        .expect("the opening authority must be admitted");
    let std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, .. }) = Project::open_on(
        workspace.root(),
        store,
        GixVersionControl::open(workspace.root()).unwrap(),
        options,
        &authority.memory(),
        &|| authority.checkpoint(),
    )
    .unwrap() else {
        panic!("the test project must open");
    };
    let std::ops::ControlFlow::Continue(operations) = Operations::builder()
        .project(*project)
        .parts(counting_parts(&Arc::new(AtomicUsize::new(0))))
        .config(
            OperationsConfig::builder()
                .bounds(ResourceBounds::builder().pass_time_budget_ms(3).build())
                .build(),
        )
        .context(authority.context())
        .build()
        .unwrap()
    else {
        panic!("the operations construction stopped");
    };
    operations
}

#[test]
fn report_cache_writer_observes_the_original_producing_deadline() {
    for qualified in [false, true] {
        for during_acquisition in [true, false] {
            let workspace = Workspace::new();
            let clock = Arc::new(ManualClock::new());
            let delayed = Arc::new(AtomicBool::new(false));
            let operations = timed_operations(&workspace, &clock, &delayed, during_acquisition);
            let (path, input) = workspace.write_image("report-writer-deadline.exe");
            operations
                .load_input(&path, &human("report-publication", "alice"))
                .unwrap()
                .continue_value()
                .expect("input loading must complete");
            let before = crate::support::complete_status(&operations).unwrap();
            delayed.store(true, Ordering::SeqCst);
            let outcome = if qualified {
                operations.produce_native(input, &[], 4).map(|_| ())
            } else {
                operations.analyze_static_cached(input, &[], 4).map(|_| ())
            };
            assert!(
                matches!(outcome,
                Err(OperationError::Journal(ref cause)) if matches!(cause.as_ref(), JournalError::Derived(DerivedError::Graph(PassStop::DeadlineReached)))),
                "expired report writer must refuse with its original deadline: {outcome:?}"
            );
            let after = crate::support::complete_status(&operations).unwrap();
            assert_eq!(after.revision, before.revision);
            assert_eq!(after.catalog, before.catalog);
            delayed.store(false, Ordering::SeqCst);
            drop(operations);
            let store = RedbStore::open(&store_path(&workspace)).unwrap();
            let reader = store.read().unwrap();
            for table in [
                precision_journal::constants::CACHE_RESULTS_TABLE,
                precision_journal::constants::CACHE_STAMPS_TABLE,
            ] {
                assert_eq!(reader.scan_from(table, &[], usize::MAX).unwrap(), []);
            }
            drop(reader);
            drop(store);
            let operations = super::support::open_with_clock(
                &workspace,
                counting_parts(&Arc::new(AtomicUsize::new(0))),
                ResourceBounds::default(),
                clock,
            );
            assert!(matches!(
                operations.produce_native(input, &[], 4),
                Ok(std::ops::ControlFlow::Continue(_))
            ));
        }
    }
}

#[test]
fn equal_report_payload_cannot_bypass_an_expired_producing_guard() {
    use precision_claims::{Producer, ProducerName, ProducerVersion};
    use precision_journal::{CacheConfiguration, CacheWriteOutcome, PublicationResources};
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{BoundRole, ResourceBound, ResourceRunOwner};
    let workspace = Workspace::new();
    let clock = Arc::new(ManualClock::new());
    let delayed = Arc::new(AtomicBool::new(false));
    let operations = timed_operations(&workspace, &clock, &delayed, false);
    let journal = operations.project().journal();
    let key = journal
        .cache_key(
            precision_binary_model::InputIdentity::of_content(b"report-identity"),
            &Producer::builder()
                .name(ProducerName::new("report-guard-fixture").unwrap())
                .version(ProducerVersion::new("1").unwrap())
                .build(),
            CacheConfiguration::of(b"equal-report"),
            precision_binary_model::InputIdentity::of_content(b"no-return-witness"),
        )
        .unwrap()
        .continue_value()
        .expect("cache key projection must complete");
    assert_eq!(
        journal.cache_result(&key, b"retained").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Stored)
    );
    let bounds = ResourceBounds::builder().pass_time_budget_ms(3).build();
    let declarations = [
        (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        (ResourceBound::PassMemory, BoundRole::Attestation),
    ]
    .into_iter()
    .collect();
    let parent = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let parent_context = PassContext::builder()
        .resources(parent.resources())
        .deadline(Deadline::starting_with(clock, bounds.pass_time_budget()))
        .build();
    let (owner, context) = parent_context
        .producer_scope(&bounds, &declarations)
        .unwrap();
    context.checkpoint().unwrap();
    delayed.store(true, Ordering::SeqCst);
    assert!(matches!(
        journal.cache_result_with_resources(
            &key,
            b"retained",
            &PublicationResources::builder().producer(&owner).build()
        ),
        Err(JournalError::Derived(DerivedError::Graph(
            PassStop::DeadlineReached
        )))
    ));
    assert!(owner.validate_publication().is_err());
    delayed.store(false, Ordering::SeqCst);
    assert_eq!(
        journal
            .cached_result(&key)
            .unwrap()
            .continue_value()
            .expect("cache read must complete")
            .as_deref(),
        Some(b"retained".as_slice())
    );
    assert_eq!(
        journal.cache_result(&key, b"retained").unwrap(),
        std::ops::ControlFlow::Continue(CacheWriteOutcome::Unchanged)
    );
}
