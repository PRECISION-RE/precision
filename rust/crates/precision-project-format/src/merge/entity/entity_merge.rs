use precision_resource_bounds::ResourceBounds;

use super::entity_content_merge::EntityContentMerge;
use crate::entity::EntityFile;
use crate::{ClaimState, MergeConflict, MergeError, MergeRecordSetMerge};

/// Result of the three-way merge of the versions of one entity file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityMerge {
    merged: EntityFile,
    conflicts: Vec<MergeConflict>,
    records: MergeRecordSetMerge,
}

impl EntityMerge {
    /// Merges `ours` and `theirs` against their common ancestor `base`, `None` when there is none.
    ///
    /// Claims merge by immutable identifier.
    /// An unchanged side yields to the other; a retraction wins over an active claim.
    /// A claim deleted by one side and changed by the other retains its changed state and side-free evidence.
    /// Complete canonical output satisfies the configured reader bounds.
    ///
    /// # Errors
    ///
    /// Element mismatch, evidence failures and complete output bound refusals remain typed.
    pub fn merge(
        base: Option<&EntityFile>,
        ours: &EntityFile,
        theirs: &EntityFile,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let content = EntityContentMerge::merge(base, ours, &[theirs], bounds)?;
        let conflicts = content
            .contested
            .iter()
            .map(|id| {
                MergeConflict::builder()
                    .claim(*id)
                    .base(ClaimState::of(base.and_then(|file| file.get(id))))
                    .ours(ClaimState::of(ours.get(id)))
                    .theirs(ClaimState::of(theirs.get(id)))
                    .build()
            })
            .collect();
        Ok(Self {
            merged: content.merged,
            conflicts,
            records: content.records,
        })
    }

    /// The merged file.
    #[must_use]
    pub const fn merged(&self) -> &EntityFile {
        &self.merged
    }

    /// The claims one side deleted and the other changed, sorted by identifier.
    #[must_use]
    pub fn conflicts(&self) -> &[MergeConflict] {
        &self.conflicts
    }

    /// Persisted fresh and carried evidence, independent of transient side-labelled diagnostics.
    #[must_use]
    pub const fn records(&self) -> &MergeRecordSetMerge {
        &self.records
    }
}
