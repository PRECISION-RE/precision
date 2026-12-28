use bon::Builder;
use precision_binary_model::InputIdentity;
use precision_claims::{EvidenceAddress, NamespaceId};

/// An attributed confirmation of the candidate output of a namespace that has no trusted baseline.
///
/// The confirmation is bound to the candidate the operator examined: the digest of its item rows and the address
/// of its evidence. A namespace whose candidate or evidence differs from the binding is refused, never confirmed.
/// Built with [`RecoveryConfirmation::builder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct RecoveryConfirmation {
    /// Namespace whose candidate output is confirmed.
    namespace: NamespaceId,
    /// Digest of the item rows of the candidate the operator examined.
    candidate: InputIdentity,
    /// Address of the evidence of the candidate the operator examined.
    evidence: EvidenceAddress,
}

impl RecoveryConfirmation {
    /// Namespace whose candidate output is confirmed.
    #[must_use]
    pub const fn namespace(&self) -> NamespaceId {
        self.namespace
    }

    /// Digest of the item rows of the candidate the operator examined.
    #[must_use]
    pub const fn candidate(&self) -> InputIdentity {
        self.candidate
    }

    /// Address of the evidence of the candidate the operator examined.
    #[must_use]
    pub const fn evidence(&self) -> EvidenceAddress {
        self.evidence
    }
}
