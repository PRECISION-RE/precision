use super::{AnalysisEvidenceMapping, AnalysisRevisionMapping};
use precision_claims::{
    EvidenceAddress, ExaminedAnalysis, ExaminedNamespace, ExaminedNamespaceEntry, NamespaceEvidence,
};
use precision_contract::precision::annotation::v1 as wire;
use precision_contract::precision::pagination::v1::PageRefusal;

#[cfg(test)]
#[path = "examined_analysis_mapping_tests.rs"]
mod tests;

/// Complete original examined evidence shared by human claims and conflict reviews.
pub(crate) struct ExaminedAnalysisMapping;

impl ExaminedAnalysisMapping {
    pub(crate) fn analysis(examined: &ExaminedAnalysis) -> wire::ExaminedAnalysis {
        wire::ExaminedAnalysis {
            revision: AnalysisRevisionMapping::revision(examined.revision).into(),
            namespaces: examined.namespaces.iter().map(Self::namespace).collect(),
            ..Default::default()
        }
    }

    fn namespace(entry: &ExaminedNamespaceEntry) -> wire::ExaminedNamespace {
        match entry {
            ExaminedNamespaceEntry::Inline(namespace) => Self::inline(namespace),
            ExaminedNamespaceEntry::Referenced(reference) => wire::ExaminedNamespace {
                namespace_id: reference.namespace.identity().to_string(),
                read_revision: AnalysisRevisionMapping::revision(reference.read_revision).into(),
                evidence_address: reference.address.identity().to_string(),
                realisation: reference.realisation.identity().to_string(),
                ..Default::default()
            },
        }
    }

    /// One page of evidence: its records, its refusals and its continuation, empty after the last record.
    pub(crate) fn evidence_page(
        namespaces: Vec<wire::NamespaceEvidence>,
        refusals: Vec<PageRefusal>,
        next: String,
    ) -> wire::GetExaminedEvidenceResponse {
        wire::GetExaminedEvidenceResponse {
            namespaces,
            refusals,
            next_page_token: (!next.is_empty()).then_some(next),
            ..Default::default()
        }
    }

    /// One record of an evidence chunk: its namespace, reads and references, named by the set it is held in.
    pub(super) fn evidence(
        record: &NamespaceEvidence,
        address: EvidenceAddress,
    ) -> wire::NamespaceEvidence {
        wire::NamespaceEvidence {
            namespace_id: record.namespace.identity().to_string(),
            evidence_address: address.identity().to_string(),
            reads: record
                .reads
                .observations()
                .iter()
                .map(AnalysisEvidenceMapping::read)
                .collect(),
            references: record
                .qualification
                .references()
                .iter()
                .map(AnalysisEvidenceMapping::reference)
                .collect(),
            ..Default::default()
        }
    }

    fn inline(namespace: &ExaminedNamespace) -> wire::ExaminedNamespace {
        wire::ExaminedNamespace {
            namespace_id: namespace.namespace.identity().to_string(),
            read_revision: AnalysisRevisionMapping::revision(namespace.read_revision).into(),
            reads: namespace
                .reads
                .observations()
                .iter()
                .map(AnalysisEvidenceMapping::read)
                .collect(),
            references: namespace
                .references
                .iter()
                .map(AnalysisEvidenceMapping::reference)
                .collect(),
            ..Default::default()
        }
    }
}
