//! Arbitration snapshots keep policy, assertions and generation on one committed read.

use crate::common::{Project, assert_edit, input, name_claim, person};
use precision_claims::{
    Combiner, FactKind, KindPolicy, OverrideTarget, PolicyOverride, RankEntry, SourceClass,
};
use precision_journal::{AppendRequest, ManifestEdit, Sequence};
use precision_resource_bounds::ResourceBounds;
use precision_store::{OpenError, Store, StoreError};
use precision_store_redb::RedbStore;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct CountedReads {
    inner: RedbStore,
    reads: Arc<AtomicUsize>,
}
impl Store for CountedReads {
    type Reader = <RedbStore as Store>::Reader;
    type Writer = <RedbStore as Store>::Writer;
    fn open(path: &Path) -> Result<Self, OpenError> {
        Ok(Self {
            inner: RedbStore::open(path)?,
            reads: Arc::new(AtomicUsize::new(0)),
        })
    }
    fn read(&self) -> Result<Self::Reader, StoreError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.read()
    }
    fn write(&self) -> Result<Self::Writer, StoreError> {
        self.inner.write()
    }
}

#[test]
fn empty_arbitration_inputs_use_exactly_one_store_read() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountedReads::open(&directory.path().join("store.redb")).unwrap();
    let reads = Arc::clone(&store.reads);
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    reads.store(0, Ordering::SeqCst);
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    assert_eq!(snapshot.sequence(), Sequence::NONE);
    assert_eq!(snapshot.entities().len(), 0);
    assert_eq!(snapshot.manifest().inputs(), []);
    assert_eq!(snapshot.resolution().facts().len(), 0);
    assert_eq!(
        snapshot
            .current_conflicts()
            .unwrap()
            .continue_value()
            .expect("conflict query completed")
            .len(),
        0
    );
}

#[test]
fn concurrent_atomic_policy_and_claim_edits_never_tear_arbitration_inputs() {
    let project = Project::new();
    let edits = 20;
    let (ready_sender, ready_receiver) = std::sync::mpsc::channel();
    let (continue_sender, continue_receiver) = std::sync::mpsc::channel();
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|threads| {
        let journal = &project.journal;
        let completed = &done;
        threads.spawn(move || {
            for index in 0..edits {
                let source = if index % 2 == 0 {
                    SourceClass::DebugInformation
                } else {
                    SourceClass::LlmDecision
                };
                let entry = PolicyOverride::builder()
                    .target(OverrideTarget::Kind {
                        kind: FactKind::Name,
                    })
                    .policy(
                        KindPolicy::builder()
                            .combiner(Combiner::PrimaryWithAliases)
                            .ranking(vec![RankEntry::any(source)])
                            .build(),
                    )
                    .decided_by(person())
                    .build();
                let claim = name_claim(1, &format!("name-{index}"), source);
                let request = AppendRequest::builder()
                    .attribution(person())
                    .edits(vec![assert_edit(&claim)])
                    .manifest_edits(vec![
                        ManifestEdit::add_input(input()),
                        ManifestEdit::override_policy(entry),
                    ])
                    .build();
                journal
                    .append(&request)
                    .unwrap()
                    .continue_value()
                    .expect("append completed");
                if index == 0 {
                    ready_sender.send(()).unwrap();
                    continue_receiver.recv().unwrap();
                }
            }
            completed.store(true, Ordering::Release);
        });
        ready_receiver.recv().unwrap();
        let first = project
            .journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed");
        assert_eq!(first.entities()[0].claims().len(), 1);
        assert_eq!(first.manifest().policy().overrides().len(), 1);
        continue_sender.send(()).unwrap();
        while !done.load(Ordering::Acquire) {
            let snapshot = project
                .journal
                .arbitration_snapshot()
                .unwrap()
                .continue_value()
                .expect("snapshot completed");
            let retained = snapshot.entities()[0].claims().len();
            assert_eq!(snapshot.manifest().policy().overrides().len(), retained);
            assert_eq!(snapshot.sequence().get(), u64::try_from(retained).unwrap());
            assert_eq!(snapshot.manifest().inputs(), [input()]);
            assert_eq!(snapshot.resolution().facts().len(), 1);
        }
    });
    let snapshot = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(snapshot.entities()[0].claims().len(), edits);
    assert_eq!(snapshot.manifest().policy().overrides().len(), edits);
    let reopened = project.reopened();
    let after = reopened
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(after.sequence(), snapshot.sequence());
    assert_eq!(after.manifest(), snapshot.manifest());
    assert_eq!(after.entities(), snapshot.entities());
}

#[test]
fn conflict_history_and_arbitration_share_exactly_one_store_read() {
    let directory = tempfile::tempdir().unwrap();
    let store = CountedReads::open(&directory.path().join("store.redb")).unwrap();
    let reads = Arc::clone(&store.reads);
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("journal open completed");
    reads.store(0, Ordering::SeqCst);
    let snapshot = journal
        .conflict_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    assert_eq!(snapshot.arbitration().sequence(), Sequence::NONE);
    assert_eq!(snapshot.files(), []);
    assert_eq!(snapshot.arbitration().entities(), []);
}
