use super::catalog_namespace::not_loaded;
use super::{AnalysisRevision, CatalogNamespace, DerivedError, DerivedRecipe, NamespaceState};
use crate::Sequence;
use precision_binary_model::InputIdentity;
use precision_claims::{Claim, NamespaceId, NativeQualification, ReadCertificate};
use std::collections::{BTreeMap, BTreeSet};

/// Derived catalogue as one operation sees it: every namespace header, and the item parts the operation loaded.
///
/// Reading an item part the catalogue left in the store is a typed refusal, never an absent value.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DerivedCatalog {
    /// Unique actual store reconstruction identity.
    pub incarnation: InputIdentity,
    /// Checked coherent derived revision.
    pub revision: Sequence,
    /// Every namespace, held with the parts the read loaded.
    pub namespaces: BTreeMap<NamespaceId, CatalogNamespace>,
    /// Canonical resource outcomes of the read; header and attestation outcomes exclude unknown metadata.
    /// Row-validation outcomes retain the known header.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    #[builder(default)]
    pub unverified: BTreeSet<super::NamespaceUnverified>,
}

impl DerivedCatalog {
    /// Refuses an affected operation whose namespace metadata could not be verified.
    ///
    /// # Errors
    /// The complete namespace operation outcome when metadata remains unverified.
    pub(crate) fn require_metadata_verified(
        &self,
        namespace: NamespaceId,
    ) -> Result<(), super::DerivedError> {
        match self.unverified.iter().find(|outcome| {
            outcome.namespace == namespace
                && outcome.operation != super::UnverifiedOperation::RowValidation
        }) {
            Some(outcome) => Err(super::DerivedError::NamespaceUnverified { outcome: *outcome }),
            None => Ok(()),
        }
    }

    /// Whether verification left the metadata of `namespace` unknown.
    pub(crate) fn metadata_unverified(&self, namespace: NamespaceId) -> bool {
        self.unverified.iter().any(|outcome| {
            outcome.namespace == namespace
                && outcome.operation != super::UnverifiedOperation::RowValidation
        })
    }

    /// Routed namespaces, including unknown headers, counted once per namespace.
    pub(crate) fn routed_namespace_count(&self) -> usize {
        let mut previous = None;
        let held = self
            .unverified
            .iter()
            .filter(|outcome| {
                let first = previous != Some(outcome.namespace);
                previous = Some(outcome.namespace);
                first && !self.namespaces.contains_key(&outcome.namespace)
            })
            .count();
        self.namespaces.len().saturating_add(held)
    }

    /// State of a namespace, `None` when the catalogue holds no header for it.
    #[must_use]
    pub fn state(&self, namespace: NamespaceId) -> Option<&NamespaceState> {
        self.namespaces.get(&namespace).map(CatalogNamespace::state)
    }

    /// Recipe of a namespace, `None` when the catalogue holds no header for it.
    #[must_use]
    pub fn recipe(&self, namespace: NamespaceId) -> Option<&DerivedRecipe> {
        self.namespaces
            .get(&namespace)
            .map(CatalogNamespace::recipe)
    }

    /// Accepted execution view of a namespace, `None` before a complete result exists or without a header.
    #[must_use]
    pub fn read_revision(&self, namespace: NamespaceId) -> Option<AnalysisRevision> {
        self.namespaces
            .get(&namespace)
            .and_then(CatalogNamespace::read_revision)
    }

    /// Claims of a namespace, `Ok(None)` when the catalogue holds no header for it.
    ///
    /// # Errors
    ///
    /// [`DerivedError::ItemsNotLoaded`] when the catalogue left the claims in the store.
    pub fn claims(&self, namespace: NamespaceId) -> Result<Option<&[Claim]>, DerivedError> {
        match self.namespaces.get(&namespace) {
            None => Ok(None),
            Some(held) => match held.claims.loaded() {
                Some(claims) => Ok(Some(claims.as_slice())),
                None => Err(not_loaded(namespace, "claims")),
            },
        }
    }

    /// Certificate of reads of a namespace, `Ok(None)` when the catalogue holds no header for it.
    ///
    /// # Errors
    ///
    /// [`DerivedError::ItemsNotLoaded`] when the catalogue left the reads in the store.
    pub fn reads(&self, namespace: NamespaceId) -> Result<Option<&ReadCertificate>, DerivedError> {
        match self.namespaces.get(&namespace) {
            None => Ok(None),
            Some(held) => match held.reads.loaded() {
                Some(reads) => Ok(Some(reads)),
                None => Err(not_loaded(namespace, "reads")),
            },
        }
    }

    /// Qualification of a namespace; `Ok(None)` when the namespace has no header or no qualification.
    ///
    /// # Errors
    ///
    /// [`DerivedError::ItemsNotLoaded`] when the catalogue left the qualification in the store.
    pub fn qualification(
        &self,
        namespace: NamespaceId,
    ) -> Result<Option<&NativeQualification>, DerivedError> {
        match self.namespaces.get(&namespace) {
            None => Ok(None),
            Some(held) => match held.qualification.loaded() {
                Some(qualification) => Ok(qualification.as_ref()),
                None => Err(not_loaded(namespace, "qualification")),
            },
        }
    }

    /// Digest of the item rows of a namespace, as its header records it; `None` without a header.
    #[must_use]
    pub fn content_digest(&self, namespace: NamespaceId) -> Option<InputIdentity> {
        self.namespaces
            .get(&namespace)
            .map(CatalogNamespace::content_digest)
    }
}

#[cfg(test)]
mod verification_tests {
    use crate::{NamespaceUnverified, UnverifiedOperation};
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn several_operation_outcomes_count_one_routed_namespace() {
        let outcome = NamespaceUnverified {
            namespace: NamespaceId::new(InputIdentity::of_content(b"held")),
            operation: UnverifiedOperation::AttestationRow,
            limit: 100,
            figure: crate::UnverifiedFigure::Exact(200),
        };
        let catalog = super::DerivedCatalog::builder()
            .incarnation(InputIdentity::of_content(b"incarnation"))
            .revision(crate::Sequence::NONE)
            .namespaces(BTreeMap::new())
            .unverified(BTreeSet::from([
                outcome,
                NamespaceUnverified {
                    operation: UnverifiedOperation::HeaderValidation,
                    ..outcome
                },
            ]))
            .build();
        assert_eq!(catalog.routed_namespace_count(), 1);
        assert!(catalog.metadata_unverified(outcome.namespace));
    }
}
