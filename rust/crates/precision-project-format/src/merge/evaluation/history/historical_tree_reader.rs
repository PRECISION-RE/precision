use std::collections::BTreeMap;
use std::ops::ControlFlow;

use bon::Builder;
use precision_version_control::{ProjectTreeWalk, RevisionId, VersionControl};

use super::HistoricalMergeError;
use crate::ProjectFile;

#[derive(Builder)]
pub(super) struct HistoricalTreeReader<'a> {
    version_control: &'a dyn VersionControl,
    #[builder(default)]
    walks: BTreeMap<RevisionId, ProjectTreeWalk>,
    #[builder(default)]
    files: BTreeMap<String, ProjectFile>,
}

impl HistoricalTreeReader<'_> {
    pub(super) fn walk(
        &mut self,
        revision: &RevisionId,
    ) -> Result<ProjectTreeWalk, HistoricalMergeError> {
        if let Some(walk) = self.walks.get(revision) {
            return Ok(walk.clone());
        }
        let mut refusal = None;
        let walk = self
            .version_control
            .walk_project_tree(
                revision,
                &mut |entry| match ProjectFile::classify(entry.path()) {
                    Ok(file) => {
                        self.files.insert(entry.path().to_owned(), file);
                        ControlFlow::Continue(())
                    }
                    Err(source) => {
                        refusal = Some(HistoricalMergeError::TreePath {
                            revision: revision.clone(),
                            path: entry.path().to_owned(),
                            source,
                        });
                        ControlFlow::Break(())
                    }
                },
            )
            .map_err(|source| HistoricalMergeError::TreeWalk {
                revision: revision.clone(),
                source: Box::new(source).into(),
            })?;
        if let Some(refusal) = refusal {
            return Err(refusal);
        }
        if walk.completion().is_break() {
            return Err(HistoricalMergeError::IncompleteTree {
                revision: revision.clone(),
            });
        }
        self.walks.insert(revision.clone(), walk.clone());
        Ok(walk)
    }

    pub(super) fn into_files(self) -> BTreeMap<String, ProjectFile> {
        self.files
    }
}
