use std::ops::ControlFlow;

use precision_version_control::{
    HistoricalProjectFile, ProjectTreeWalk, RevisionId, VersionControlError,
};

use super::project_tree_visitor::ProjectTreeVisitor;
use crate::constants::PROJECT_DIRECTORY;
use crate::repository::GixVersionControl;

impl GixVersionControl {
    pub(crate) fn historical_project_tree(
        &self,
        revision: &RevisionId,
        visit: &mut dyn FnMut(&HistoricalProjectFile) -> ControlFlow<()>,
    ) -> Result<ProjectTreeWalk, VersionControlError> {
        let repo = self.repo();
        let commit = repo
            .find_commit(Self::object_id(revision)?)
            .map_err(|error| VersionControlError::git("read a historical project commit", error))?;
        let tree = commit.tree().map_err(|error| {
            VersionControlError::git("read a historical project commit tree", error)
        })?;
        let Some(entry) = tree
            .lookup_entry([PROJECT_DIRECTORY.as_bytes()])
            .map_err(|error| {
                VersionControlError::git("look up the historical project root", error)
            })?
        else {
            return Ok(ProjectTreeWalk::builder()
                .completion(ControlFlow::Continue(()))
                .build());
        };
        if !entry.mode().is_tree() {
            return Err(VersionControlError::HistoricalProjectRootKind {
                revision: revision.clone(),
                mode: u32::from(entry.mode().value()),
            });
        }
        let root = entry.object_id();
        let project = repo
            .find_tree(root)
            .map_err(|error| VersionControlError::git("read the historical project root", error))?;
        let mut delegate = ProjectTreeVisitor::new(revision, visit);
        project
            .traverse()
            .depthfirst(&mut delegate)
            .map_err(|error| VersionControlError::git("walk the historical project tree", error))?;
        if let Some(error) = delegate.error {
            return Err(error);
        }
        Ok(ProjectTreeWalk::builder()
            .root(Self::revision(root)?)
            .completion(delegate.completion)
            .build())
    }
}
