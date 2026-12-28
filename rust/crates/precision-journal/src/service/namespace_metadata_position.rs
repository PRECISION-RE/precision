use precision_claims::NamespaceId;

use crate::FamilyGeneration;

/// Fixed route position retained after complete source and continuation validation.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(super) struct NamespaceMetadataPosition {
    pub(super) namespace: NamespaceId,
    pub(super) generation: FamilyGeneration,
}
