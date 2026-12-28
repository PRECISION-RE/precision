use std::collections::BTreeSet;

use precision_resource_bounds::ResourceBounds;
use precision_version_control::{CommitMetadata, RevisionId, VersionControl};

use super::HistoricalMergeError;
use super::historical_file_reader::HistoricalFileReader;
use super::merge_base_queries::MergeBaseQueries;
use crate::FileMerge;
use crate::constants::MIN_EVALUATED_MERGE_PARENTS;

/// Real ancestor or dependency-ordered recursive semantic merge levels, without invented Git identities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalMergeBase {
    initial: Option<RevisionId>,
    merges: Vec<Vec<RevisionId>>,
}

impl HistoricalMergeBase {
    /// Reconstructs every pairwise best base, or the deterministic original octopus base.
    /// Multiple bases are merged against their own recursively reconstructed common ancestors.
    ///
    /// # Errors
    /// Non-merge metadata, original graph failures and repeated unresolved base sets remain typed.
    pub fn for_commit(
        version_control: &dyn VersionControl,
        commit: &CommitMetadata,
    ) -> Result<Self, HistoricalMergeError> {
        let parents = commit.parents();
        if parents.len() < MIN_EVALUATED_MERGE_PARENTS {
            return Err(HistoricalMergeError::NotMerge {
                revision: commit.id().clone(),
                parents: parents.len(),
            });
        }
        let mut queries = MergeBaseQueries::new(version_control);
        let mut bases = if let [first, second] = parents {
            queries.pairwise(first, second)?
        } else {
            version_control
                .octopus_merge_base(parents)
                .map_err(|source| HistoricalMergeError::OctopusBase {
                    parents: parents.to_vec(),
                    source: Box::new(source).into(),
                })?
                .into_iter()
                .collect()
        };
        let mut merges = Vec::new();
        let mut seen = BTreeSet::new();
        while bases.len() > 1 {
            if !seen.insert(bases.clone()) {
                return Err(HistoricalMergeError::RecursiveBaseCycle { revisions: bases });
            }
            let earlier = queries.common(&bases)?;
            merges.push(bases);
            bases = earlier;
        }
        merges.reverse();
        Ok(Self {
            initial: bases.pop(),
            merges,
        })
    }

    /// Every distinct real revision whose project paths can contribute to this ancestor.
    pub fn revisions(&self) -> impl Iterator<Item = &RevisionId> {
        self.initial
            .iter()
            .chain(self.merges.iter().flatten())
            .collect::<BTreeSet<_>>()
            .into_iter()
    }

    /// Whether semantic reconstruction combines multiple real ancestor versions.
    #[must_use]
    pub fn is_virtual(&self) -> bool {
        !self.merges.is_empty()
    }

    /// Reads one canonical ancestor file with bounded real inputs and bounded semantic output at each level.
    /// Empty bytes represent genuine absent ancestry or content, independently of the working copy.
    ///
    /// # Errors
    /// Canonical path refusal, exact revision read failures and original virtual merge causes remain typed.
    pub fn read_file(
        &self,
        version_control: &dyn VersionControl,
        path: &str,
        bounds: &ResourceBounds,
    ) -> Result<Vec<u8>, HistoricalMergeError> {
        HistoricalFileReader::classify(path)?;
        let reader = HistoricalFileReader::builder()
            .version_control(version_control)
            .bounds(bounds)
            .build();
        let read = |revision: &RevisionId| reader.read(revision, path);
        let mut bytes = self
            .initial
            .as_ref()
            .map(read)
            .transpose()?
            .unwrap_or_default();
        for parents in &self.merges {
            let versions = parents.iter().map(read).collect::<Result<Vec<_>, _>>()?;
            let (first, remaining) = versions
                .split_first()
                .ok_or(HistoricalMergeError::VirtualParentsAbsent)?;
            let remaining: Vec<_> = remaining.iter().map(Vec::as_slice).collect();
            bytes = FileMerge::merge_parents(path, &bytes, first, &remaining, bounds)
                .map_err(|source| HistoricalMergeError::VirtualMerge {
                    parents: parents.clone(),
                    path: path.to_owned(),
                    source: Box::new(source).into(),
                })?
                .bytes()
                .to_vec();
        }
        Ok(bytes)
    }
}
