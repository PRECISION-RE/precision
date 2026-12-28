use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceEvidence, NamespaceId};
use serde::{Deserialize, Serialize};

/// One logical namespace followed by arrays in the order of the five counts below.
/// Counts describe the next lines. They never reserve storage on a reader.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EvidenceLayout {
    pub(super) namespace: NamespaceId,
    pub(super) mapping: InputIdentity,
    pub(super) reads: usize,
    pub(super) references: usize,
    pub(super) return_reads: usize,
    pub(super) return_queries: usize,
    pub(super) refusals: usize,
}

impl From<&NamespaceEvidence> for EvidenceLayout {
    fn from(record: &NamespaceEvidence) -> Self {
        Self {
            namespace: record.namespace,
            mapping: record.qualification.mapping,
            reads: record.reads.observations().len(),
            references: record.qualification.references.len(),
            return_reads: record.qualification.return_reads.len(),
            return_queries: record.qualification.return_queries.len(),
            refusals: record.qualification.refusals.len(),
        }
    }
}
