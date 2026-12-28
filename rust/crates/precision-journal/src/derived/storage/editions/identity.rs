use precision_binary_model::InputIdentity;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::WireValue;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use crate::DerivedError;

/// Digest of a complete immutable namespace production envelope.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(transparent)]
#[wire(view = EditionIdentityView)]
#[wire_source(error = EditionIdentitySourceError, constructed, buffered_error = EditionIdentityBufferedSourceError)]
pub(crate) struct EditionIdentity(InputIdentity);

impl EditionIdentity {
    /// Hashes the complete producing envelope inside the caller's live memory account.
    ///
    /// # Errors
    /// Original hash-state admission or canonical identity emission refusal.
    pub(super) fn of_value(
        value: &dyn WireValue,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    ) -> Result<Self, DerivedError> {
        super::super::emission::hash_value(value, memory).map(Self)
    }

    /// Complete producing-envelope digest, including the producing-attestation identity.
    pub(crate) const fn new(identity: InputIdentity) -> Self {
        Self(identity)
    }

    /// Original digest bytes used by immutable source keys.
    pub(crate) const fn identity(self) -> InputIdentity {
        self.0
    }

    /// Borrows the producing-envelope digest.
    pub(super) const fn digest(&self) -> &[u8; super::super::keys::NAMESPACE_KEY_LEN] {
        self.0.digest()
    }
}
