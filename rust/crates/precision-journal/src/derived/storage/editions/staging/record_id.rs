use precision_claims::{ClaimId, Element};

use crate::derived::storage::RowKind;
use crate::schema::FamilyRole;

/// Fixed facts sufficient to reconstruct one exact source-bound physical key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::derived::storage::editions) enum ImmutableRecordId {
    Production,
    Attestation,
    Claim(ClaimId),
    Ordinal { kind: RowKind, ordinal: u64 },
    Owner(ClaimId),
    Element { claim: ClaimId, element: Element },
}

impl ImmutableRecordId {
    pub(super) const fn role(self) -> FamilyRole {
        match self {
            Self::Production => FamilyRole::Namespaces,
            Self::Attestation => FamilyRole::Attestations,
            Self::Claim(_) | Self::Ordinal { .. } => FamilyRole::Items,
            Self::Owner(_) => FamilyRole::Owners,
            Self::Element { .. } => FamilyRole::Elements,
        }
    }
}
