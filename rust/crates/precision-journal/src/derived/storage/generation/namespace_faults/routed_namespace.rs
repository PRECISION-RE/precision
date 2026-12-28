use std::num::NonZeroUsize;

use precision_claims::NamespaceId;

use crate::{DerivedError, FamilyGeneration};

/// Verified route and optional index of its first attributed fault.
pub(super) struct RoutedNamespace {
    pub(super) generation: FamilyGeneration,
    pub(super) namespace: NamespaceId,
    pub(super) damage: Option<NonZeroUsize>,
}

impl RoutedNamespace {
    pub(super) fn owns_damage(&self, failure: &DerivedError) -> bool {
        failure.establishes_namespace_damage(&self.namespace, self.generation)
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::InputIdentity;
    use precision_resource_bounds::{ResourceBounds, ScopedMemory};

    use super::*;
    use crate::derived::storage::stored_row::{AttestationSourceOwner, open_bound_attestation};

    #[test]
    fn an_attestation_syntax_refusal_applies_only_to_its_verified_owner() {
        let namespace = NamespaceId::new(InputIdentity::of_content(b"attestation owner"));
        let generation = FamilyGeneration::FIRST;
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let failure = open_bound_attestation(
            b"{",
            &memory,
            Some(AttestationSourceOwner {
                namespace: namespace.identity_ref().digest(),
                generation,
            }),
        )
        .unwrap_err();
        assert!(matches!(failure, DerivedError::StoredAttestationSyntax(_)));
        assert_exclusive_owner(namespace, generation, &failure);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn only_a_completed_index_check_can_attribute_a_rejected_claim_object() {
        use crate::JournalError;
        use crate::derived::error::StoredClaimCheck;
        use crate::derived::storage::stored_row::open_stored_checked;
        use precision_claims::Claim;

        let namespace = NamespaceId::new(InputIdentity::of_content(b"claim owner"));
        let generation = FamilyGeneration::FIRST;
        let coordinates = || (namespace, generation, InputIdentity::of_content(b"edition"));
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let rejected =
            || open_stored_checked::<Claim, _>(br#"{"other":1}"#, &memory, &|| Ok(())).unwrap_err();
        let JournalError::Derived(request) =
            StoredClaimCheck::Item.bind(rejected(), &[1; 32], coordinates)
        else {
            panic!("expected an item error")
        };
        assert!(matches!(request, DerivedError::ClaimShapeRevalidation(_)));
        assert!(!request.establishes_namespace_damage(&namespace, generation));
        drop(request);
        assert_eq!(memory.retained_bytes(), 0);
        let JournalError::Derived(proof) =
            StoredClaimCheck::Index.bind(rejected(), &[1; 32], coordinates)
        else {
            panic!("expected an index error")
        };
        assert!(matches!(proof, DerivedError::StoredClaimShape(_)));
        assert_exclusive_owner(namespace, generation, &proof);
        drop(proof);
        assert_eq!(memory.retained_bytes(), 0);
    }

    fn assert_exclusive_owner(
        namespace: NamespaceId,
        generation: FamilyGeneration,
        failure: &DerivedError,
    ) {
        assert!(failure.prevents_damage_attribution());
        assert!(
            RoutedNamespace {
                namespace,
                generation,
                damage: None
            }
            .owns_damage(failure)
        );
        let other = NamespaceId::new(InputIdentity::of_content(b"other namespace"));
        assert!(
            !RoutedNamespace {
                namespace: other,
                generation,
                damage: None
            }
            .owns_damage(failure)
        );
        let later = FamilyGeneration::new(std::num::NonZeroU64::new(2).unwrap());
        assert!(
            !RoutedNamespace {
                namespace,
                generation: later,
                damage: None
            }
            .owns_damage(failure)
        );
    }
}
