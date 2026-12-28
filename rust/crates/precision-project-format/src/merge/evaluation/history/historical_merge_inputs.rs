use std::collections::BTreeMap;

use precision_resource_bounds::ResourceBounds;
use precision_version_control::{CommitMetadata, ProjectTreeWalk, RevisionId, VersionControl};

use super::historical_file_reader::HistoricalFileReader;
use super::historical_tree_reader::HistoricalTreeReader;
use super::{HistoricalFileVersions, HistoricalMergeBase, HistoricalMergeError};
use crate::ProjectFile;

/// Complete canonical path domain and authentic graph/tree inputs of one real historical merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalMergeInputs {
    metadata: CommitMetadata,
    ancestor: HistoricalMergeBase,
    ancestor_trees: Vec<ProjectTreeWalk>,
    parent_trees: Vec<ProjectTreeWalk>,
    committed_tree: ProjectTreeWalk,
    files: BTreeMap<String, ProjectFile>,
}

impl HistoricalMergeInputs {
    /// Loads exact commit metadata and every contributing real tree, without loading blob bodies.
    /// The path union includes ancestor-only deletions and all original parents.
    ///
    /// # Errors
    /// Metadata, graph, tree, path and incomplete-walk failures prevent a complete input result.
    pub fn load(
        version_control: &dyn VersionControl,
        revision: &RevisionId,
    ) -> Result<Self, HistoricalMergeError> {
        let metadata = super::historical_metadata::read_metadata(version_control, revision)?;
        Self::from_metadata(version_control, metadata)
    }

    pub(in crate::merge::evaluation) fn from_metadata(
        version_control: &dyn VersionControl,
        metadata: CommitMetadata,
    ) -> Result<Self, HistoricalMergeError> {
        let ancestor = HistoricalMergeBase::for_commit(version_control, &metadata)?;
        let mut trees = HistoricalTreeReader::builder()
            .version_control(version_control)
            .build();
        let ancestor_trees = ancestor
            .revisions()
            .map(|revision| trees.walk(revision))
            .collect::<Result<_, _>>()?;
        let parent_trees = metadata
            .parents()
            .iter()
            .map(|parent| trees.walk(parent))
            .collect::<Result<_, _>>()?;
        let committed_tree = trees.walk(metadata.id())?;
        Ok(Self {
            metadata,
            ancestor,
            ancestor_trees,
            parent_trees,
            committed_tree,
            files: trees.into_files(),
        })
    }

    /// Original metadata read from the requested real commit.
    #[must_use]
    pub const fn metadata(&self) -> &CommitMetadata {
        &self.metadata
    }

    /// Real content contributors and dependency-ordered virtual ancestor plan.
    #[must_use]
    pub const fn ancestor(&self) -> &HistoricalMergeBase {
        &self.ancestor
    }

    /// Complete real contributor trees in the canonical order of `ancestor().revisions()`.
    #[must_use]
    pub fn ancestor_trees(&self) -> &[ProjectTreeWalk] {
        &self.ancestor_trees
    }

    /// Complete scoped trees in the original actual parent order.
    #[must_use]
    pub fn parent_trees(&self) -> &[ProjectTreeWalk] {
        &self.parent_trees
    }

    /// Complete scoped tree of the exact committed revision.
    #[must_use]
    pub const fn committed_tree(&self) -> &ProjectTreeWalk {
        &self.committed_tree
    }

    /// Sorted distinct canonical paths and families across every real input tree.
    pub fn files(&self) -> impl Iterator<Item = (&str, ProjectFile)> {
        self.files.iter().map(|(path, file)| (path.as_str(), *file))
    }

    /// Reads one observed historical path on demand, admitting every real input and virtual output.
    ///
    /// # Errors
    /// Unobserved or invalid paths, original bounded reads and virtual semantic failures remain typed.
    pub fn read_file(
        &self,
        version_control: &dyn VersionControl,
        path: &str,
        bounds: &ResourceBounds,
    ) -> Result<HistoricalFileVersions, HistoricalMergeError> {
        HistoricalFileReader::classify(path)?;
        let file =
            self.files
                .get(path)
                .copied()
                .ok_or_else(|| HistoricalMergeError::UnobservedPath {
                    path: path.to_owned(),
                })?;
        let reader = HistoricalFileReader::builder()
            .version_control(version_control)
            .bounds(bounds)
            .build();
        let ancestor = self.ancestor.read_file(version_control, path, bounds)?;
        let parents = self
            .metadata
            .parents()
            .iter()
            .map(|revision| reader.read(revision, path))
            .collect::<Result<_, _>>()?;
        let committed = reader.read(self.metadata.id(), path)?;
        Ok(HistoricalFileVersions {
            file,
            ancestor,
            parents,
            committed,
        })
    }
}
