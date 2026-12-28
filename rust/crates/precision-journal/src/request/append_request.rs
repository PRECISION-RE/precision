use bon::Builder;
use precision_attribution::TrackedAttribution;
use precision_claims::NamespaceId;

use super::ConflictReviewRequest;
use super::entity_edit::EntityEdit;
use super::manifest_edit::ManifestEdit;
use super::recovery_confirmation::RecoveryConfirmation;
use crate::revision::RevisionName;

/// A request to append an edit to the journal.
///
/// The journal applies the edits to the current files and to the current manifest inside the transaction that
/// appends the entry, so a request never carries a stale image. Built with [`AppendRequest::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct AppendRequest {
    expected_analysis_revision: Option<crate::AnalysisRevision>,
    base: Option<RevisionName>,
    attribution: TrackedAttribution,
    edits: Vec<EntityEdit>,
    #[builder(default)]
    manifest_edits: Vec<ManifestEdit>,
    #[builder(default)]
    reviews: Vec<ConflictReviewRequest>,
    #[builder(default)]
    drift_confirmations: Vec<NamespaceId>,
    #[builder(default)]
    recovery_confirmations: Vec<RecoveryConfirmation>,
}

impl AppendRequest {
    /// Confirmations of the candidate output of namespaces that have no trusted baseline, each bound to the
    /// candidate it names.
    #[must_use]
    pub fn recovery_confirmations(&self) -> &[RecoveryConfirmation] {
        &self.recovery_confirmations
    }

    /// Namespaces whose drifted output this request confirms as the new baseline.
    #[must_use]
    pub fn drift_confirmations(&self) -> &[NamespaceId] {
        &self.drift_confirmations
    }

    /// Optional complete examined view admitted before any canonical mutation.
    #[must_use]
    pub const fn expected_analysis_revision(&self) -> Option<crate::AnalysisRevision> {
        self.expected_analysis_revision
    }

    /// Revision the edit is made on.
    #[must_use]
    pub const fn base(&self) -> Option<&RevisionName> {
        self.base.as_ref()
    }

    /// Attribution of the edit at the tracking level in force.
    #[must_use]
    pub const fn attribution(&self) -> &TrackedAttribution {
        &self.attribution
    }

    /// The edits, by element.
    #[must_use]
    pub fn edits(&self) -> &[EntityEdit] {
        &self.edits
    }

    /// Expected conflict reviews validated against the transactional pre-image.
    #[must_use]
    pub fn reviews(&self) -> &[ConflictReviewRequest] {
        &self.reviews
    }

    /// The edits of the manifest, in the order they apply.
    #[must_use]
    pub fn manifest_edits(&self) -> &[ManifestEdit] {
        &self.manifest_edits
    }
}
