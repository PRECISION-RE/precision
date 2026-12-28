use precision_binary_model::InputIdentity;
use precision_claims::{Claim, NamespaceId, NativeQualification, ReadCertificate};

use super::storage::NamespaceHeader;
#[cfg(test)]
use super::storage::namespace_parts;
use super::{
    AnalysisRevision, DerivedError, DerivedNamespace, NamespaceEvidenceMemo, NamespaceState, Part,
};
use crate::derived::DerivedRecipe;
use serde::{Deserialize, Serialize};

/// One namespace as a catalogue read holds it: its header, and the item parts the read loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogNamespace {
    /// Recipe, state, execution view, evidence memo, counts and content digest.
    pub(crate) header: NamespaceHeader,
    /// Claim rows.
    pub(crate) claims: Part<Vec<Claim>>,
    /// Read observation rows.
    pub(crate) reads: Part<ReadCertificate>,
    /// Qualification rows, `Loaded(None)` for a namespace without a qualification.
    pub(crate) qualification: Part<Option<NativeQualification>>,
}

impl CatalogNamespace {
    /// The namespace with every part loaded, its header computed from the parts.
    ///
    /// # Errors
    ///
    /// Refused encoding of the namespace rows.
    #[cfg(test)]
    pub(crate) fn from_full(
        namespace: NamespaceId,
        held: DerivedNamespace,
    ) -> Result<Self, DerivedError> {
        let (header, _) = namespace_parts(namespace, &held)?;
        Ok(Self {
            header,
            claims: Part::Loaded(held.claims),
            reads: Part::Loaded(held.reads),
            qualification: Part::Loaded(held.qualification),
        })
    }

    /// The namespace as a full value; every part must be loaded.
    ///
    /// # Errors
    ///
    /// [`DerivedError::ItemsNotLoaded`] for a part this catalogue left in the store.
    pub fn to_full(&self, namespace: NamespaceId) -> Result<DerivedNamespace, DerivedError> {
        let Part::Loaded(claims) = &self.claims else {
            return Err(not_loaded(namespace, "claims"));
        };
        let Part::Loaded(reads) = &self.reads else {
            return Err(not_loaded(namespace, "reads"));
        };
        let Part::Loaded(qualification) = &self.qualification else {
            return Err(not_loaded(namespace, "qualification"));
        };
        Ok(DerivedNamespace {
            recipe: self.header.recipe.clone(),
            claims: claims.clone(),
            reads: reads.clone(),
            qualification: qualification.clone(),
            read_revision: self.header.read_revision,
            state: self.header.state.clone(),
            evidence: self.header.evidence,
        })
    }

    /// Claims of the namespace; `None` when this catalogue leaves them in the store.
    #[must_use]
    pub fn claims(&self) -> Option<&[Claim]> {
        self.claims.loaded().map(Vec::as_slice)
    }

    /// Reads of the namespace; `None` when this catalogue leaves them in the store.
    #[must_use]
    pub fn reads(&self) -> Option<&ReadCertificate> {
        self.reads.loaded()
    }

    /// Qualification of the namespace; `None` when it has none or this catalogue leaves it in the store.
    #[must_use]
    pub fn qualification(&self) -> Option<&NativeQualification> {
        self.qualification.loaded().and_then(Option::as_ref)
    }

    /// Recipe of the namespace, read from its header.
    #[must_use]
    pub const fn recipe(&self) -> &DerivedRecipe {
        &self.header.recipe
    }

    /// Current arbitration eligibility, read from the header.
    #[must_use]
    pub const fn state(&self) -> &NamespaceState {
        &self.header.state
    }

    /// Accepted execution view, `None` before a complete result exists.
    #[must_use]
    pub const fn read_revision(&self) -> Option<AnalysisRevision> {
        self.header.read_revision
    }

    /// Evidence memo, present exactly when the namespace is qualified.
    pub(crate) const fn evidence(&self) -> Option<NamespaceEvidenceMemo> {
        self.header.evidence
    }

    /// Digest of the item rows, as the header records it.
    pub(crate) const fn content_digest(&self) -> InputIdentity {
        self.header.content_digest
    }

    /// Replaces the state in the header, the single record of the state.
    pub(crate) fn set_state(&mut self, state: NamespaceState) {
        self.header.state = state;
    }

    /// Digest of the item rows last confirmed for the namespace.
    pub(crate) const fn confirmed_content_digest(&self) -> Option<InputIdentity> {
        self.header.confirmed_content_digest
    }

    /// Replaces the confirmed content digest in the header.
    pub(crate) fn set_confirmed_content_digest(&mut self, digest: InputIdentity) {
        self.header.confirmed_content_digest = Some(digest);
    }

    /// Header of the namespace, which the header-only write rewrites.
    pub(crate) const fn header(&self) -> &NamespaceHeader {
        &self.header
    }
}

/// The refusal of a read of a part the catalogue left in the store.
pub(crate) const fn not_loaded(namespace: NamespaceId, part: &'static str) -> DerivedError {
    DerivedError::ItemsNotLoaded { namespace, part }
}
