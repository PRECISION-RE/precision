use precision_attribution::TrackedAttribution;
use precision_claims::{ConflictId, Element};
use precision_project_format::MergeRecordId;

use crate::entry::OperationKind;
use crate::numbering::Sequence;

/// Notice that an entry was appended, keyed by its sequence number: what a surface pushes to its subscribers.
///
/// A subscriber that missed events reads the entries from the last sequence number it saw.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder)]
pub struct ChangeEvent {
    sequence: Sequence,
    elements: Vec<Element>,
    conflicts: Vec<ConflictId>,
    #[builder(default)]
    merge_reviews: Vec<MergeRecordId>,
    manifest_changed: bool,
    attribution: TrackedAttribution,
    operation: OperationKind,
}

impl ChangeEvent {
    /// The entry that was appended.
    #[must_use]
    pub const fn sequence(&self) -> Sequence {
        self.sequence
    }

    /// The elements whose files changed, sorted.
    #[must_use]
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// Conflict review files whose retained histories changed, sorted by identifier.
    #[must_use]
    pub fn conflicts(&self) -> &[ConflictId] {
        &self.conflicts
    }

    /// Immutable merge-review files whose histories changed, sorted by semantic identity.
    #[must_use]
    pub fn merge_reviews(&self) -> &[MergeRecordId] {
        &self.merge_reviews
    }

    /// Whether the entry changed the project manifest.
    #[must_use]
    pub const fn manifest_changed(&self) -> bool {
        self.manifest_changed
    }

    /// Attribution of the change.
    #[must_use]
    pub const fn attribution(&self) -> &TrackedAttribution {
        &self.attribution
    }

    /// What produced the entry.
    #[must_use]
    pub const fn operation(&self) -> OperationKind {
        self.operation
    }
}
