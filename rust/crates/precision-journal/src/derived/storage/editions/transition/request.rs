use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_resource_bounds::RunAttestation;

use crate::NamespaceState;
use crate::derived::FamilyTables;
use crate::derived::storage::editions::namespace_candidate::NamespaceCandidate;

/// Proposed lifecycle and baseline with optional complete replacement production.
#[derive(Debug, bon::Builder)]
pub(in crate::derived::storage) struct NamespaceChange<'candidate, 'tables> {
    pub(super) namespace: NamespaceId,
    pub(super) tables: &'tables FamilyTables,
    pub(super) candidate: Option<NamespaceCandidate<'candidate>>,
    pub(super) attestation: Option<&'candidate RunAttestation>,
    pub(super) state: &'candidate NamespaceState,
    pub(super) confirmed_digest: Option<InputIdentity>,
}
