use precision_binary_model::{InputIdentity, InputIdentityHasher};
use precision_claims::NamespaceId;

use super::StoredRowCause;
use crate::FamilyGeneration;
use crate::derived::storage::RowKind;

/// An invalid Claim object at a complete stored item key.
#[derive(Debug, thiserror::Error)]
#[error("invalid Claim object at key {item_key:?} of {namespace:?}, family {generation:?}")]
pub struct StoredClaimShapeFailure {
    namespace: NamespaceId,
    generation: FamilyGeneration,
    item_key: InputIdentity,
    #[source]
    source: StoredRowCause,
}

impl StoredClaimShapeFailure {
    /// The complete key includes both digests, the kind and the Claim suffix. Retain its identity
    /// without enlarging the result slot of every journal operation.
    pub(super) fn at_key(
        (namespace, generation, edition): (NamespaceId, FamilyGeneration, InputIdentity),
        claim: &[u8; 32],
        source: StoredRowCause,
    ) -> Self {
        let mut key = InputIdentityHasher::new();
        key.update(namespace.identity_ref().digest());
        key.update(edition.digest());
        key.update(&[RowKind::Claim.tag()]);
        key.update(claim);
        Self {
            namespace,
            generation,
            item_key: key.finish(),
            source,
        }
    }

    /// Namespace of the stored item.
    #[must_use]
    pub const fn namespace(&self) -> &NamespaceId {
        &self.namespace
    }

    /// Physical generation holding the item.
    #[must_use]
    pub const fn generation(&self) -> &FamilyGeneration {
        &self.generation
    }

    /// Identity of the complete physical item key, independent of the rejected object.
    #[must_use]
    pub const fn item_key(&self) -> &InputIdentity {
        &self.item_key
    }

    /// Original model refusal with its retained diagnostics.
    #[must_use]
    pub const fn original(&self) -> &StoredRowCause {
        &self.source
    }

    pub(crate) fn original_mut(&mut self) -> &mut StoredRowCause {
        &mut self.source
    }
}
