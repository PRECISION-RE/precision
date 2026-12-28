use precision_journal_model::AnalysisRevision;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::{EvidenceAddress, EvidenceDigest};
use crate::{NamespaceId, RealisationDigest};

/// One examined namespace referenced by a conflict acknowledgement or resolution.
///
/// The semantic namespace is the key the reference is compared under. The realisation that produced the evidence and
/// the view it was validated at are history: they are kept, never compared.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize, WireModel, WireSource,
)]
#[wire_source(error = ExaminedNamespaceReferenceSourceError, constructed, buffered_error = ExaminedNamespaceReferenceBufferedSourceError)]
#[serde(deny_unknown_fields)]
#[wire(view = ExaminedNamespaceReferenceView)]
pub struct ExaminedNamespaceReference {
    /// Semantic namespace the evidence was examined under; the key of the reference.
    pub namespace: NamespaceId,
    /// Digest of the examined content; the identity the review revision compares.
    pub digest: EvidenceDigest,
    /// Realisation that produced the examined content; history.
    pub realisation: RealisationDigest,
    /// View at which the acknowledged evidence was validated; history.
    pub read_revision: AnalysisRevision,
    /// Stored-byte address of the evidence record.
    pub address: EvidenceAddress,
}
