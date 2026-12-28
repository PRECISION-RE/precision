use std::cell::RefCell;
use std::ops::ControlFlow;

use precision_version_control::{RevisionId, VersionControlError};

use crate::repository::GixVersionControl;

/// Minimum parent count of a merge commit.
const MERGE_PARENT_COUNT: usize = 2;

impl GixVersionControl {
    /// Visits merge ancestors until the visitor stops or every uncertified path ends.
    pub(crate) fn historical_merges(
        &self,
        tip: &RevisionId,
        visit: &mut dyn FnMut(&RevisionId) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, VersionControlError> {
        let repo = self.repo();
        let shallow = repo.shallow_commits().map_err(|error| {
            VersionControlError::git("read historical shallow frontiers", error)
        })?;
        let failure = RefCell::new(None);
        let walk = repo
            .rev_walk([Self::object_id(tip)?])
            .selected(|id| {
                if failure.borrow().is_some() {
                    return false;
                }
                match Self::metadata_of(&repo, id.to_owned()) {
                    Ok(metadata) => {
                        if metadata.is_evaluation_boundary() {
                            return false;
                        }
                        if !metadata.parents().is_empty()
                            && shallow.as_ref().is_some_and(|commits| {
                                commits.binary_search(&id.to_owned()).is_ok()
                            })
                        {
                            *failure.borrow_mut() =
                                Some(VersionControlError::HistoricalAncestryTruncated {
                                    revision: metadata.id().clone(),
                                });
                            return false;
                        }
                        true
                    }
                    Err(error) => {
                        *failure.borrow_mut() = Some(error);
                        false
                    }
                }
            })
            .map_err(|error| VersionControlError::git("start the historical merge walk", error))?;
        for commit in walk {
            if let Some(error) = failure.borrow_mut().take() {
                return Err(error);
            }
            let commit = commit.map_err(|error| {
                VersionControlError::git("walk historical merge ancestry", error)
            })?;
            if commit.parent_ids.len() >= MERGE_PARENT_COUNT
                && visit(&Self::revision(commit.id)?).is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
        }
        if let Some(error) = failure.into_inner() {
            return Err(error);
        }
        Ok(ControlFlow::Continue(()))
    }
}
