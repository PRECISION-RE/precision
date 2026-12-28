use bon::Builder;
use precision_attribution::TrackedAttribution;
use serde::{Deserialize, Serialize};

use super::entity_change::EntityChange;
use super::manifest_change::ManifestChange;
use super::operation_kind::OperationKind;
use super::{ConflictChange, EvidenceChange, MergeReviewChange};
use crate::numbering::Sequence;
use crate::revision::RevisionName;

/// One durable change of the project state.
///
/// The entry binds the revision of the version-control layer it was made on and the complete content of every
/// file it touches before and after, together with the attribution at the recorded tracking level; the input of
/// each entity file is named by the element of the file, and the manifest is a file of the entry like the others. It stays in the journal after it is materialized, since undo needs it.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalEntry {
    sequence: Sequence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<RevisionName>,
    attribution: TrackedAttribution,
    operation: OperationKind,
    changes: Vec<EntityChange>,
    #[builder(default)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    conflicts: Vec<ConflictChange>,
    #[builder(default)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    merge_reviews: Vec<MergeReviewChange>,
    #[builder(default)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    evidence: Vec<EvidenceChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manifest: Option<ManifestChange>,
}

impl JournalEntry {
    /// Position of the entry in the journal.
    #[must_use]
    pub const fn sequence(&self) -> Sequence {
        self.sequence
    }

    /// Revision the entry was made on, `None` before the first checkpoint or without version control.
    #[must_use]
    pub const fn base(&self) -> Option<&RevisionName> {
        self.base.as_ref()
    }

    /// Attribution of the change at the recorded tracking level.
    #[must_use]
    pub const fn attribution(&self) -> &TrackedAttribution {
        &self.attribution
    }

    /// What produced the entry.
    #[must_use]
    pub const fn operation(&self) -> OperationKind {
        self.operation
    }

    /// The files the entry changes, sorted by element.
    #[must_use]
    pub fn changes(&self) -> &[EntityChange] {
        &self.changes
    }

    /// Complete review-file changes in conflict identifier order.
    #[must_use]
    pub fn conflicts(&self) -> &[ConflictChange] {
        &self.conflicts
    }

    /// Complete immutable merge-review changes in semantic record identity order.
    #[must_use]
    pub fn merge_reviews(&self) -> &[MergeReviewChange] {
        &self.merge_reviews
    }

    /// Evidence files this entry adds.
    #[must_use]
    pub fn evidence(&self) -> &[EvidenceChange] {
        &self.evidence
    }

    /// The change of the project manifest the entry makes, if it makes one.
    #[must_use]
    pub const fn manifest(&self) -> Option<&ManifestChange> {
        self.manifest.as_ref()
    }
}
