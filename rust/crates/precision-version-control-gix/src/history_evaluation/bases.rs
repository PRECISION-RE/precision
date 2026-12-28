use precision_version_control::{RevisionId, VersionControlError};

use crate::repository::GixVersionControl;

impl GixVersionControl {
    /// All best common ancestors in full-identity order.
    pub(crate) fn historical_merge_bases(
        &self,
        first: &RevisionId,
        second: &RevisionId,
    ) -> Result<Vec<RevisionId>, VersionControlError> {
        let repo = self.repo();
        let cache = repo
            .commit_graph_if_enabled()
            .map_err(|error| VersionControlError::git("open the merge-base commit graph", error))?;
        let mut graph = repo.revision_graph(cache.as_ref());
        let mut bases = repo
            .merge_bases_many_with_graph(
                Self::object_id(first)?,
                &[Self::object_id(second)?],
                &mut graph,
            )
            .map_err(|error| VersionControlError::git("find all merge bases", error))?
            .into_iter()
            .map(|id| Self::revision(id.detach()))
            .collect::<Result<Vec<_>, _>>()?;
        bases.sort();
        bases.dedup();
        Ok(bases)
    }

    /// Deterministically ordered inputs for the common octopus ancestor.
    pub(crate) fn historical_octopus_base(
        &self,
        parents: &[RevisionId],
    ) -> Result<Option<RevisionId>, VersionControlError> {
        let repo = self.repo();
        let mut parents = parents
            .iter()
            .map(Self::object_id)
            .collect::<Result<Vec<_>, _>>()?;
        parents.sort();
        parents.dedup();
        repo.merge_base_octopus(parents)
            .map_err(|error| VersionControlError::git("find the octopus merge base", error))?
            .map(|id| Self::revision(id.detach()))
            .transpose()
    }
}
