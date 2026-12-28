use precision_claims::{EvidenceDigest, ExaminedNamespace, ExaminedNamespaceEntry, NamespaceId};
use serde::Serialize;

use super::evidence_term::EvidenceTerm;
use crate::constants::LEGACY_EXAMINED_TERM_DOMAIN;
use crate::{RecordError, encode_record};
use precision_binary_model::InputIdentity;

/// One examined namespace as a review revision sees it: its semantic key and its evidence term.
///
/// Terms order by the semantic key first, so the order of the examined namespaces never changes the review revision.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ExaminedTerm {
    namespace: NamespaceId,
    evidence: EvidenceTerm,
}

impl ExaminedTerm {
    /// Term of one examined entry: a reference by its content digest, inline content by its legacy term.
    ///
    /// # Errors
    /// [`RecordError::Encode`] when inline content cannot be canonically encoded.
    pub(crate) fn of_entry(entry: &ExaminedNamespaceEntry) -> Result<Self, RecordError> {
        match entry {
            ExaminedNamespaceEntry::Inline(examined) => Self::legacy(examined),
            ExaminedNamespaceEntry::Referenced(reference) => {
                Ok(Self::current(reference.namespace, reference.digest))
            }
        }
    }

    /// Term of namespace evidence examined under a semantic namespace, by its content digest.
    #[must_use]
    pub fn current(namespace: NamespaceId, digest: EvidenceDigest) -> Self {
        Self {
            namespace,
            evidence: EvidenceTerm::Current(digest),
        }
    }

    /// Term of a legacy inline examined namespace, over its exact namespace and its reads and references.
    ///
    /// The read view is history and stays out of the term.
    ///
    /// # Errors
    /// [`RecordError::Encode`] when the legacy content cannot be canonically encoded.
    pub(crate) fn legacy(examined: &ExaminedNamespace) -> Result<Self, RecordError> {
        let canonical =
            encode_record(&(examined.namespace, &examined.reads, &examined.references))?;
        let mut framed = Vec::with_capacity(LEGACY_EXAMINED_TERM_DOMAIN.len() + canonical.len());
        framed.extend_from_slice(LEGACY_EXAMINED_TERM_DOMAIN);
        framed.extend_from_slice(&canonical);
        Ok(Self {
            namespace: examined.namespace,
            evidence: EvidenceTerm::Legacy(InputIdentity::of_content(&framed)),
        })
    }
}
