use super::super::{
    fact_metadata_mapping::FactMetadataMapping, fact_reference_mapping::FactReferenceMapping,
    stage_mapping::StageMapping,
};
use precision_claims::{NativeReference, ReadObservation, ReadSelector};
use precision_contract::precision::annotation::v1 as wire;

/// Original analysis reads and qualified instruction witnesses across public evidence views.
pub(crate) struct AnalysisEvidenceMapping;

impl AnalysisEvidenceMapping {
    pub(super) fn read(observation: &ReadObservation) -> wire::AnalysisReadObservation {
        wire::AnalysisReadObservation {
            selector: Self::selector(observation.selector()).into(),
            witness: observation.witness().to_string(),
            ..Default::default()
        }
    }

    pub(super) fn selector(selector: &ReadSelector) -> wire::AnalysisReadSelector {
        use wire::analysis_read_selector::Query;
        let query = match selector {
            ReadSelector::Fact { fact } => Query::Fact(Box::new(FactReferenceMapping::fact(*fact))),
            ReadSelector::Enumeration { input, stage, kind } => {
                Query::Enumeration(Box::new(wire::AnalysisEnumerationRead {
                    input: input.map(|identity| identity.to_string()),
                    stage: stage.map(|stage| StageMapping::stage(stage).into()),
                    kind: FactMetadataMapping::fact_kind(*kind).into(),
                    ..Default::default()
                }))
            }
            ReadSelector::Unmapped {
                input,
                address,
                mapping,
                kind,
            } => Query::Unmapped(Box::new(wire::AnalysisUnmappedRead {
                input: input.to_string(),
                address: address.get(),
                mapping: mapping.to_string(),
                kind: FactMetadataMapping::fact_kind(*kind).into(),
                ..Default::default()
            })),
            ReadSelector::Upstream { namespace } => {
                Query::UpstreamNamespace(namespace.identity().to_string())
            }
            ReadSelector::Selection => Query::Selection(true),
            ReadSelector::Policy => Query::Policy(true),
        };
        wire::AnalysisReadSelector {
            query: Some(query),
            ..Default::default()
        }
    }

    pub(super) fn reference(reference: &NativeReference) -> wire::QualifiedInstructionReference {
        wire::QualifiedInstructionReference {
            input: reference.input().to_string(),
            instruction: reference.instruction().get(),
            source: StageMapping::address(reference.source()).into(),
            target: StageMapping::address(reference.target()).into(),
            kind: FactMetadataMapping::reference_kind(reference.kind()).into(),
            instruction_bytes: reference.bytes().to_vec(),
            ..Default::default()
        }
    }
}
