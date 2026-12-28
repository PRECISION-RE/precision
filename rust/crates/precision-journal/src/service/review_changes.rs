use crate::{ClaimEdit, ConflictChange, EntityEdit, EvidenceChange, ManifestEdit};
use precision_claims::{ConflictAcknowledgement, ConflictResolutionAction};

/// Validated review history and its exact action-derived edits in one append transaction.
#[derive(Default)]
pub(super) struct ReviewChanges {
    pub(super) conflicts: Vec<ConflictChange>,
    pub(super) edits: Vec<EntityEdit>,
    pub(super) manifest_edits: Vec<ManifestEdit>,
    pub(super) evidence: Vec<EvidenceChange>,
}

impl ReviewChanges {
    /// Adds the stored evidence files a reviewed analysis references, once per address.
    pub(super) fn include_evidence(&mut self, files: &[precision_project_format::StoredEvidence]) {
        for file in files {
            if !self
                .evidence
                .iter()
                .any(|change| change.address() == file.address())
            {
                self.evidence.push(EvidenceChange::added(file));
            }
        }
    }

    pub(super) fn include_action(&mut self, review: &ConflictAcknowledgement) {
        match review.resolution() {
            Some(ConflictResolutionAction::Claims { claims }) => {
                self.edits.extend(claims.iter().map(|claim| {
                    EntityEdit::new(
                        claim.content().element(),
                        vec![ClaimEdit::assert(claim.clone())],
                    )
                }));
            }
            Some(ConflictResolutionAction::Policy { decision }) => {
                self.manifest_edits
                    .push(ManifestEdit::override_policy(decision.clone()));
            }
            None => {}
        }
    }
}
