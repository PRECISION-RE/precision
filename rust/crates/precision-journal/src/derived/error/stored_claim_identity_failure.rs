use std::error::Error;

use precision_binary_model::InputIdentity;
use precision_claims::{Claim, ClaimError, ClaimId, NamespaceId};
use precision_wire_model::{SourceFailureClass, SourceModel};

use super::{DerivedError, StoredClaimShapeFailure, StoredModelRefusal, StoredRowCause};
use crate::{FamilyGeneration, JournalError};

type ClaimValidationError = StoredModelRefusal<<Claim as SourceModel>::Error>;

#[derive(Clone, Copy, Debug)]
enum StoredKeyIdentity {
    Declared,
    Derived,
}

/// An original Claim identity mismatch bound to its stored item key.
#[derive(Debug, thiserror::Error)]
#[error(
    "the stored Claim in edition {edition:?} of {namespace:?}, family {generation:?}, has inconsistent identity"
)]
pub struct StoredClaimIdentityFailure {
    namespace: NamespaceId,
    generation: FamilyGeneration,
    edition: InputIdentity,
    /// The original retained mismatch already contains both possible key identifiers.
    key_identity: StoredKeyIdentity,
    #[source]
    source: StoredRowCause,
}

impl StoredClaimIdentityFailure {
    /// Namespace of the exact stored item key.
    #[must_use]
    pub const fn namespace(&self) -> &NamespaceId {
        &self.namespace
    }

    /// Physical generation of the exact stored item key.
    #[must_use]
    pub const fn generation(&self) -> &FamilyGeneration {
        &self.generation
    }

    /// Producing edition named in the exact stored item key.
    #[must_use]
    pub const fn edition(&self) -> &InputIdentity {
        &self.edition
    }

    /// Identity matched to the stored key, borrowed from the original mismatch.
    ///
    /// # Panics
    /// The retained source is not the identity mismatch its construction proved, which no constructor allows.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "construction proves the identity mismatch at this depth of the source"
    )]
    pub fn claim(&self) -> &ClaimId {
        let mismatch = self
            .source
            .source()
            .and_then(Error::source)
            .and_then(Error::source)
            .and_then(mismatch_identities)
            .expect("proved original Claim mismatch");
        match self.key_identity {
            StoredKeyIdentity::Declared => mismatch.0,
            StoredKeyIdentity::Derived => mismatch.1,
        }
    }

    /// Original typed diagnostic and its retained resource custody.
    #[must_use]
    pub const fn original(&self) -> &StoredRowCause {
        &self.source
    }

    pub(crate) fn original_mut(&mut self) -> &mut StoredRowCause {
        &mut self.source
    }
}

/// The item scan can only request revalidation. A completed exact index lookup proves the owner.
pub(crate) enum StoredClaimCheck {
    Item,
    Index,
}

impl StoredClaimCheck {
    pub(crate) fn bind(
        self,
        failure: JournalError,
        key: &[u8; 32],
        coordinates: impl FnOnce() -> (NamespaceId, FamilyGeneration, InputIdentity),
    ) -> JournalError {
        let JournalError::Derived(DerivedError::InitialStoredModelInspection {
            classification: SourceFailureClass::SemanticRejection,
            source,
        }) = failure
        else {
            return failure;
        };
        let root = source
            .source()
            .and_then(|cause| cause.downcast_ref::<ClaimValidationError>());
        if root.is_some_and(|root| root.source.rejects_stored_shape()) {
            let proof = StoredClaimShapeFailure::at_key(coordinates(), key, source);
            return match self {
                Self::Item => DerivedError::ClaimShapeRevalidation(proof),
                Self::Index => DerivedError::StoredClaimShape(proof),
            }
            .into();
        }
        let identity = root
            .and_then(|root| root.source.source())
            .and_then(mismatch_identities);
        let key_identity = match identity {
            Some((declared, _)) if declared.digest() == key => Some(StoredKeyIdentity::Declared),
            Some((_, derived)) if derived.digest() == key => Some(StoredKeyIdentity::Derived),
            _ => None,
        };
        if let Some(key_identity) = key_identity {
            let (namespace, generation, edition) = coordinates();
            let proof = StoredClaimIdentityFailure {
                namespace,
                generation,
                edition,
                key_identity,
                source,
            };
            return match self {
                Self::Item => DerivedError::ClaimIdentityRevalidation(proof),
                Self::Index => DerivedError::StoredClaimIdentity(proof),
            }
            .into();
        }
        DerivedError::InitialStoredModelInspection {
            classification: SourceFailureClass::SemanticRejection,
            source,
        }
        .into()
    }
}

fn mismatch_identities<'cause>(
    cause: &'cause (dyn Error + 'static),
) -> Option<(&'cause ClaimId, &'cause ClaimId)> {
    match cause.downcast_ref::<ClaimError>()? {
        ClaimError::IdMismatch { declared, derived } => Some((declared, derived)),
        _ => None,
    }
}
