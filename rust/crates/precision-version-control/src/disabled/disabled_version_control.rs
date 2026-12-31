use std::ops::ControlFlow;
use std::path::Path;

use crate::checkpoint::{CheckpointRequest, WrittenCheckpoint};
use crate::engine::VersionControl;
use crate::error::VersionControlError;
use crate::history::{CommitMetadata, CommitSummary, HistoricalProjectFile, ProjectTreeWalk};
use crate::merge_driver::MergeDriverRegistration;
use crate::revision::RevisionId;
use crate::status::{GitOperation, TrackedPath, TreeStatus};
use crate::support::{Capabilities, Capability};

/// Version control turned off by the user: it declares no capability and has no history.
///
/// The project still keeps its journal, its tree and its undo; it simply has no checkpoint to make.
#[derive(Debug, Clone, Copy, Default)]
pub struct DisabledVersionControl;

impl DisabledVersionControl {
    const fn unsupported(capability: Capability) -> VersionControlError {
        VersionControlError::Unsupported { capability }
    }
}

impl VersionControl for DisabledVersionControl {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn tip(&self) -> Result<Option<RevisionId>, VersionControlError> {
        Ok(None)
    }

    fn write_checkpoint(
        &self,
        _request: &CheckpointRequest,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        Err(Self::unsupported(Capability::Commit))
    }

    fn validate_checkpoint(&self, _written: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        Err(Self::unsupported(Capability::Commit))
    }

    fn advance(&self, _written: &WrittenCheckpoint) -> Result<(), VersionControlError> {
        Err(Self::unsupported(Capability::Commit))
    }

    fn describe_checkpoint(
        &self,
        _commit: &RevisionId,
    ) -> Result<WrittenCheckpoint, VersionControlError> {
        Err(Self::unsupported(Capability::History))
    }

    fn status(&self) -> Result<TreeStatus, VersionControlError> {
        Ok(TreeStatus::default())
    }

    fn tracked_below(&self, _folder: &Path) -> Result<Vec<TrackedPath>, VersionControlError> {
        Ok(Vec::new())
    }

    fn operation_in_progress(&self) -> Result<Option<GitOperation>, VersionControlError> {
        Ok(None)
    }

    fn ensure_merge_driver(
        &self,
        _merge_driver_command: &str,
    ) -> Result<MergeDriverRegistration, VersionControlError> {
        Err(Self::unsupported(Capability::MergeDriver))
    }

    fn history(&self, _limit: usize) -> Result<Vec<CommitSummary>, VersionControlError> {
        Ok(Vec::new())
    }

    fn walk_merge_history(
        &self,
        _tip: &RevisionId,
        _visit: &mut dyn FnMut(&RevisionId) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, VersionControlError> {
        Err(Self::unsupported(Capability::MergeEvaluation))
    }

    fn commit_metadata(
        &self,
        _revision: &RevisionId,
    ) -> Result<CommitMetadata, VersionControlError> {
        Err(Self::unsupported(Capability::MergeEvaluation))
    }

    fn merge_bases(
        &self,
        _first: &RevisionId,
        _second: &RevisionId,
    ) -> Result<Vec<RevisionId>, VersionControlError> {
        Err(Self::unsupported(Capability::MergeEvaluation))
    }

    fn octopus_merge_base(
        &self,
        _parents: &[RevisionId],
    ) -> Result<Option<RevisionId>, VersionControlError> {
        Err(Self::unsupported(Capability::MergeEvaluation))
    }

    fn walk_project_tree(
        &self,
        _revision: &RevisionId,
        _visit: &mut dyn FnMut(&HistoricalProjectFile) -> ControlFlow<()>,
    ) -> Result<ProjectTreeWalk, VersionControlError> {
        Err(Self::unsupported(Capability::MergeEvaluation))
    }

    fn read_project_file(
        &self,
        _revision: &RevisionId,
        _path: &str,
        _limit_bytes: u64,
    ) -> Result<Option<Vec<u8>>, VersionControlError> {
        Err(Self::unsupported(Capability::MergeEvaluation))
    }
}

#[cfg(test)]
mod tests {
    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};

    use super::DisabledVersionControl;
    use crate::checkpoint::{CheckpointRequest, JournalSpan};
    use crate::engine::VersionControl;
    use crate::error::VersionControlError;
    use crate::support::Capability;

    fn request() -> CheckpointRequest {
        let record = AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("operator").unwrap())
            .build();
        CheckpointRequest::builder()
            .attribution(TrackingLevel::Complete.project(&record))
            .span(JournalSpan::new(1, 1))
            .format("0.0.0")
            .summary("checkpoint")
            .files(Vec::new())
            .build()
    }

    #[test]
    fn it_declares_no_capability_and_has_no_history() {
        let disabled = DisabledVersionControl;
        assert_eq!(disabled.capabilities().iter().count(), 0);
        assert_eq!(disabled.tip().unwrap(), None);
        assert!(disabled.status().unwrap().is_clean());
        assert_eq!(disabled.history(10).unwrap(), []);
    }

    #[test]
    fn a_checkpoint_is_refused_as_unsupported_rather_than_faked() {
        let error = DisabledVersionControl
            .write_checkpoint(&request())
            .unwrap_err();
        assert!(matches!(
            error,
            VersionControlError::Unsupported {
                capability: Capability::Commit
            }
        ));
    }

    #[test]
    fn every_evaluation_method_is_unsupported_through_the_object_safe_interface() {
        let disabled: &dyn VersionControl = &DisabledVersionControl;
        let revision = crate::RevisionId::new("a".repeat(40)).unwrap();
        let mut visited = false;
        let errors = [
            disabled
                .walk_merge_history(&revision, &mut |_| {
                    visited = true;
                    std::ops::ControlFlow::Continue(())
                })
                .unwrap_err(),
            disabled.commit_metadata(&revision).unwrap_err(),
            disabled
                .walk_project_tree(&revision, &mut |_| {
                    visited = true;
                    std::ops::ControlFlow::Continue(())
                })
                .unwrap_err(),
            disabled.merge_bases(&revision, &revision).unwrap_err(),
            disabled
                .octopus_merge_base(std::slice::from_ref(&revision))
                .unwrap_err(),
            disabled
                .read_project_file(&revision, "precision/project.json", 1)
                .unwrap_err(),
        ];
        assert!(!visited);
        for error in errors {
            assert!(matches!(
                error,
                VersionControlError::Unsupported {
                    capability: Capability::MergeEvaluation,
                }
            ));
        }
    }
}
