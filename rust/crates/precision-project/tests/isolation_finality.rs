//! Diagnostic finality across the two real catalogue preparations of project opening.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a broken fixture fails the test"
)]

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use precision_journal::{FamilyFaultSite, FamilyGeneration};
use precision_project::constants::{LOCAL_STATE_DIRECTORY, STORE_FILE_NAME};
use precision_project::{OpenAttempt, OpenOptions, OpenOutcome, Project, ProjectError};
use precision_resource_bounds::{
    BoundRole, ResourceBound, ResourceBoundError, ResourceBounds, ResourceRunError,
    RootResourceScope, ScopedMemory,
};
use precision_store::{SharedStore, Store as _, StoreRead as _, StoreWriter as _, TableName};
use precision_store_redb::RedbStore;
use precision_version_control::{
    Capabilities, Capability, CheckpointRequest, CommitMetadata, CommitSummary,
    DisabledVersionControl, GitOperation, HistoricalProjectFile, MergeDriverRegistration,
    ProjectTreeWalk, RevisionId, TrackedPath, TreeStatus, VersionControl, VersionControlError,
    WrittenCheckpoint,
};

const OPENING_GENERATION: u64 = 1;
const RECOVERY_GENERATION: u64 = 2;
const READY_GENERATION: u64 = 3;
const LAYOUT_SELECTOR_KEY: &[u8] = b"layout-selector";

#[derive(Debug)]
struct RecoveryDamage {
    store: SharedStore<RedbStore>,
    refuse_after_recovery: bool,
}

impl VersionControl for RecoveryDamage {
    fn capabilities(&self) -> Capabilities {
        Capabilities::new([Capability::MergeDriver])
    }

    fn ensure_merge_driver(
        &self,
        _command: &str,
    ) -> Result<MergeDriverRegistration, VersionControlError> {
        assert_eq!(selected_generation(&self.store), RECOVERY_GENERATION);
        damage_catalogue(&self.store, RECOVERY_GENERATION);
        Ok(MergeDriverRegistration::Registered)
    }

    fn tip(&self) -> Result<Option<RevisionId>, VersionControlError> {
        if self.refuse_after_recovery && selected_generation(&self.store) == READY_GENERATION {
            return Err(VersionControlError::Unsupported {
                capability: Capability::History,
            });
        }
        DisabledVersionControl.tip()
    }

    fn write_checkpoint(
        &self,
        request: &CheckpointRequest,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        DisabledVersionControl.write_checkpoint(request)
    }

    fn validate_checkpoint(
        &self,
        checkpoint: &WrittenCheckpoint,
    ) -> Result<(), VersionControlError> {
        DisabledVersionControl.validate_checkpoint(checkpoint)
    }

    fn advance(&self, checkpoint: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        DisabledVersionControl.advance(checkpoint)
    }

    fn describe_checkpoint(
        &self,
        revision: &RevisionId,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        DisabledVersionControl.describe_checkpoint(revision)
    }

    fn status(&self) -> Result<TreeStatus, VersionControlError> {
        DisabledVersionControl.status()
    }

    fn tracked_below(&self, folder: &Path) -> Result<Vec<TrackedPath>, VersionControlError> {
        DisabledVersionControl.tracked_below(folder)
    }

    fn operation_in_progress(&self) -> Result<Option<GitOperation>, VersionControlError> {
        DisabledVersionControl.operation_in_progress()
    }

    fn history(&self, limit: usize) -> Result<Vec<CommitSummary>, VersionControlError> {
        DisabledVersionControl.history(limit)
    }

    fn walk_merge_history(
        &self,
        tip: &RevisionId,
        visit: &mut dyn FnMut(&RevisionId) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, VersionControlError> {
        DisabledVersionControl.walk_merge_history(tip, visit)
    }

    fn commit_metadata(
        &self,
        revision: &RevisionId,
    ) -> Result<CommitMetadata, VersionControlError> {
        DisabledVersionControl.commit_metadata(revision)
    }

    fn merge_bases(
        &self,
        first: &RevisionId,
        second: &RevisionId,
    ) -> Result<Vec<RevisionId>, VersionControlError> {
        DisabledVersionControl.merge_bases(first, second)
    }

    fn octopus_merge_base(
        &self,
        parents: &[RevisionId],
    ) -> Result<Option<RevisionId>, VersionControlError> {
        DisabledVersionControl.octopus_merge_base(parents)
    }

    fn walk_project_tree(
        &self,
        revision: &RevisionId,
        visit: &mut dyn FnMut(&HistoricalProjectFile) -> ControlFlow<()>,
    ) -> Result<ProjectTreeWalk, VersionControlError> {
        DisabledVersionControl.walk_project_tree(revision, visit)
    }

    fn read_project_file(
        &self,
        revision: &RevisionId,
        path: &str,
        limit_bytes: u64,
    ) -> Result<Option<Vec<u8>>, VersionControlError> {
        DisabledVersionControl.read_project_file(revision, path, limit_bytes)
    }
}

fn selected_generation(store: &SharedStore<RedbStore>) -> u64 {
    let reader = store.read().unwrap();
    let record = reader
        .get(
            precision_journal::constants::STATE_TABLE,
            LAYOUT_SELECTOR_KEY,
        )
        .unwrap()
        .unwrap();
    u64::from_be_bytes(record[1..].try_into().unwrap())
}

fn damage_catalogue(store: &SharedStore<RedbStore>, generation: u64) {
    let table = format!("derived-catalog-g{generation}");
    let mut writer = store.write().unwrap();
    let table = TableName::new(&table).unwrap();
    assert!(writer.get(table, b"current").unwrap().is_some());
    writer.delete(table, b"current").unwrap();
    writer.commit().unwrap();
}

fn charged_bytes_after_result(scope: &Arc<RootResourceScope>, bounds: &ResourceBounds) -> u64 {
    let ceiling = bounds.limit(ResourceBound::PassMemory);
    let usage = scope.memory();
    let observed =
        scope
            .owner()
            .resources()
            .check_usage(ResourceBound::PassMemory, &usage, ceiling);
    let Err(ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        attempted,
        limit,
    })) = observed
    else {
        panic!("completed scope PassMemory debit required: {observed:?}");
    };
    assert_eq!(limit, ceiling);
    attempted - limit
}

#[test]
fn opening_or_holding_the_store_uses_the_supplied_account_for_the_first_layout_check() {
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join(LOCAL_STATE_DIRECTORY);
    std::fs::create_dir(&state).unwrap();
    let store = RedbStore::open(&state.join(STORE_FILE_NAME)).unwrap();
    let name = TableName::new("derived-items-reserved-elsewhere").unwrap();
    let mut writer = store.write().unwrap();
    writer.put(name, b"row", b"preserved").unwrap();
    writer.commit().unwrap();
    drop(store);

    let bounds = ResourceBounds::builder().pass_memory_bytes(16).build();
    let limited = ScopedMemory::new(&bounds);
    let _sibling = limited.reserve(12).unwrap();
    let attempt = Project::<RedbStore, _>::prepare_open_or_hold(
        directory.path(),
        DisabledVersionControl,
        OpenOptions::builder().build(),
        &limited,
        &|| Ok(()),
    );
    let Err(ProjectError::Journal(error)) = attempt else {
        panic!("the original memory account must refuse the inventory");
    };
    assert!(matches!(
        error,
        precision_journal::JournalError::Derived(precision_journal::DerivedError::Bound(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 16,
                ..
            }
        ))
    ));
    assert_eq!(limited.retained_bytes(), 12);

    let bounds = ResourceBounds::default();
    let admitted = ScopedMemory::new(&bounds);
    let attempt = Project::<RedbStore, _>::prepare_open_or_hold(
        directory.path(),
        DisabledVersionControl,
        OpenOptions::builder().build(),
        &admitted,
        &|| Ok(()),
    )
    .unwrap();
    assert!(matches!(
        attempt,
        ControlFlow::Continue((OpenAttempt::Refused(_), _))
    ));
}

#[test]
fn project_open_finalizes_both_catalogue_reports_only_on_acceptance() {
    let bounds = ResourceBounds::default();
    let mut declarations = precision_pass_host::PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassMemory, BoundRole::Attestation);
    let (reference, _reference_frame, initial_scratch) =
        RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0).unwrap();
    drop(initial_scratch);
    let baseline = charged_bytes_after_result(&reference, &bounds);

    for accept in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let store = SharedStore::<RedbStore>::open(&directory.path().join("journal.redb")).unwrap();
        let live_only = ScopedMemory::new(&bounds);
        let create = Project::open_on(
            directory.path(),
            store.share(),
            DisabledVersionControl,
            OpenOptions::builder().create(true).build(),
            &live_only,
            &|| Ok(()),
        )
        .unwrap();
        assert!(matches!(
            &create,
            ControlFlow::Continue(OpenOutcome::Opened { .. })
        ));
        drop(create);
        damage_catalogue(&store, OPENING_GENERATION);
        let connector = RecoveryDamage {
            store: store.share(),
            refuse_after_recovery: !accept,
        };
        let (scope, _scope_frame, initial_scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        drop(initial_scratch);
        let run = scope.owner().resources();
        let memory = ScopedMemory::new(&run);
        let opened = Project::open_on(
            directory.path(),
            store.share(),
            connector,
            OpenOptions::builder()
                .bounds(bounds)
                .merge_driver_command("test merge-driver".to_owned())
                .build(),
            &memory,
            &|| Ok(()),
        );
        assert_eq!(selected_generation(&store), READY_GENERATION);
        if accept {
            let Ok(ControlFlow::Continue(OpenOutcome::Opened { project, .. })) = opened else {
                panic!("ready project with two reports required: {opened:?}");
            };
            let reports = project.journal().family_isolations();
            assert_eq!(reports.len(), 2);
            for (report, expected) in reports
                .iter()
                .zip([OPENING_GENERATION, RECOVERY_GENERATION])
            {
                let generation =
                    FamilyGeneration::new(std::num::NonZeroU64::new(expected).unwrap());
                assert_eq!(report.advance.sealed, [generation]);
                assert_eq!(report.faults[0].site, FamilyFaultSite::Root);
                assert!(matches!(
                    report.cause.as_ref(),
                    precision_journal::JournalError::Derived(
                        precision_journal::DerivedError::MissingCatalog
                    )
                ));
            }
            drop(reports);
            drop(project);
        } else {
            assert!(matches!(
                opened,
                Err(ProjectError::VersionControl(
                    VersionControlError::Unsupported {
                        capability: Capability::History
                    }
                ))
            ));
        }
        assert_eq!(memory.retained_bytes(), 0);
        drop(memory);
        let debit = charged_bytes_after_result(&scope, &bounds);
        if accept {
            assert!(debit > baseline);
        } else {
            assert_eq!(debit, baseline);
        }
    }
}
