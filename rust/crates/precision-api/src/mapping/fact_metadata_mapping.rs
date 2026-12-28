use precision_claims::{CrossReferenceKind, EvidenceClass, FactKind, SourceClass};
use precision_contract::precision::annotation::v1 as wire;

/// Shared projection of claim and conflict metadata.
pub(super) struct FactMetadataMapping;

impl FactMetadataMapping {
    pub(super) fn parse_kind(
        value: buffa::EnumValue<wire::FactKind>,
    ) -> Result<FactKind, connectrpc::ConnectError> {
        match value.as_known() {
            Some(wire::FactKind::FACT_KIND_NAME) => Ok(FactKind::Name),
            Some(wire::FactKind::FACT_KIND_COMMENT) => Ok(FactKind::Comment),
            Some(wire::FactKind::FACT_KIND_NO_RETURN) => Ok(FactKind::NoReturn),
            Some(wire::FactKind::FACT_KIND_FUNCTION_BOUNDARIES) => Ok(FactKind::FunctionBoundaries),
            Some(wire::FactKind::FACT_KIND_CALL_TARGETS) => Ok(FactKind::CallTargets),
            Some(wire::FactKind::FACT_KIND_CROSS_REFERENCES) => Ok(FactKind::CrossReferences),
            Some(wire::FactKind::FACT_KIND_SWITCH_LAYOUT) => Ok(FactKind::SwitchLayout),
            Some(wire::FactKind::FACT_KIND_SWITCH_TARGETS) => Ok(FactKind::SwitchTargets),
            Some(wire::FactKind::FACT_KIND_CALLING_CONVENTION) => Ok(FactKind::CallingConvention),
            Some(wire::FactKind::FACT_KIND_PROTOTYPE) => Ok(FactKind::Prototype),
            Some(wire::FactKind::FACT_KIND_DATA_TYPE) => Ok(FactKind::DataType),
            Some(wire::FactKind::FACT_KIND_UNSPECIFIED) | None => Err(
                super::input_validation::InputValidation::enumeration("fact.kind"),
            ),
        }
    }

    pub(super) fn parse_source(
        value: buffa::EnumValue<wire::SourceClass>,
    ) -> Result<SourceClass, connectrpc::ConnectError> {
        match value.as_known() {
            Some(wire::SourceClass::SOURCE_CLASS_HUMAN_DECISION) => Ok(SourceClass::HumanDecision),
            Some(wire::SourceClass::SOURCE_CLASS_LLM_DECISION) => Ok(SourceClass::LlmDecision),
            Some(wire::SourceClass::SOURCE_CLASS_DEBUG_INFORMATION) => {
                Ok(SourceClass::DebugInformation)
            }
            Some(wire::SourceClass::SOURCE_CLASS_IMPORTED_SOURCE) => {
                Ok(SourceClass::ImportedSource)
            }
            Some(wire::SourceClass::SOURCE_CLASS_TYPE_LIBRARY) => Ok(SourceClass::TypeLibrary),
            Some(wire::SourceClass::SOURCE_CLASS_LIBRARY_SIGNATURE) => {
                Ok(SourceClass::LibrarySignature)
            }
            Some(wire::SourceClass::SOURCE_CLASS_FOREIGN_IMPORT) => Ok(SourceClass::ForeignImport),
            Some(wire::SourceClass::SOURCE_CLASS_DYNAMIC_OBSERVATION) => {
                Ok(SourceClass::DynamicObservation)
            }
            Some(wire::SourceClass::SOURCE_CLASS_BINARY_DERIVED_PROOF) => {
                Ok(SourceClass::BinaryDerivedProof)
            }
            Some(wire::SourceClass::SOURCE_CLASS_ANALYSIS_HEURISTIC) => {
                Ok(SourceClass::AnalysisHeuristic)
            }
            Some(wire::SourceClass::SOURCE_CLASS_LLM_SUGGESTION) => Ok(SourceClass::LlmSuggestion),
            Some(wire::SourceClass::SOURCE_CLASS_UNSPECIFIED) | None => Err(
                super::input_validation::InputValidation::enumeration("policy.source"),
            ),
        }
    }

    pub(super) fn parse_evidence(
        value: buffa::EnumValue<wire::EvidenceClass>,
    ) -> Result<EvidenceClass, connectrpc::ConnectError> {
        match value.as_known() {
            Some(wire::EvidenceClass::EVIDENCE_CLASS_EXACT) => Ok(EvidenceClass::Exact),
            Some(wire::EvidenceClass::EVIDENCE_CLASS_REANCHORED) => Ok(EvidenceClass::Reanchored),
            Some(wire::EvidenceClass::EVIDENCE_CLASS_UNANCHORED) => Ok(EvidenceClass::Unanchored),
            Some(wire::EvidenceClass::EVIDENCE_CLASS_UNSPECIFIED) | None => Err(
                super::input_validation::InputValidation::enumeration("policy.evidence"),
            ),
        }
    }

    pub(super) const fn membership(
        membership: precision_claims::Membership,
    ) -> wire::ReferenceMembership {
        match membership {
            precision_claims::Membership::Included => {
                wire::ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED
            }
            precision_claims::Membership::Excluded => {
                wire::ReferenceMembership::REFERENCE_MEMBERSHIP_EXCLUDED
            }
        }
    }

    pub(super) const fn fact_kind(kind: FactKind) -> wire::FactKind {
        match kind {
            FactKind::Name => wire::FactKind::FACT_KIND_NAME,
            FactKind::Comment => wire::FactKind::FACT_KIND_COMMENT,
            FactKind::NoReturn => wire::FactKind::FACT_KIND_NO_RETURN,
            FactKind::FunctionBoundaries => wire::FactKind::FACT_KIND_FUNCTION_BOUNDARIES,
            FactKind::CallTargets => wire::FactKind::FACT_KIND_CALL_TARGETS,
            FactKind::CrossReferences => wire::FactKind::FACT_KIND_CROSS_REFERENCES,
            FactKind::SwitchLayout => wire::FactKind::FACT_KIND_SWITCH_LAYOUT,
            FactKind::SwitchTargets => wire::FactKind::FACT_KIND_SWITCH_TARGETS,
            FactKind::CallingConvention => wire::FactKind::FACT_KIND_CALLING_CONVENTION,
            FactKind::Prototype => wire::FactKind::FACT_KIND_PROTOTYPE,
            FactKind::DataType => wire::FactKind::FACT_KIND_DATA_TYPE,
        }
    }

    pub(super) const fn reference_kind(kind: CrossReferenceKind) -> wire::CrossReferenceKind {
        match kind {
            CrossReferenceKind::Call => wire::CrossReferenceKind::CROSS_REFERENCE_KIND_CALL,
            CrossReferenceKind::Jump => wire::CrossReferenceKind::CROSS_REFERENCE_KIND_JUMP,
            CrossReferenceKind::Data => wire::CrossReferenceKind::CROSS_REFERENCE_KIND_DATA,
        }
    }

    pub(super) const fn evidence(evidence: EvidenceClass) -> wire::EvidenceClass {
        match evidence {
            EvidenceClass::Exact => wire::EvidenceClass::EVIDENCE_CLASS_EXACT,
            EvidenceClass::Reanchored => wire::EvidenceClass::EVIDENCE_CLASS_REANCHORED,
            EvidenceClass::Unanchored => wire::EvidenceClass::EVIDENCE_CLASS_UNANCHORED,
        }
    }

    pub(super) const fn source_class(source: SourceClass) -> wire::SourceClass {
        match source {
            SourceClass::HumanDecision => wire::SourceClass::SOURCE_CLASS_HUMAN_DECISION,
            SourceClass::LlmDecision => wire::SourceClass::SOURCE_CLASS_LLM_DECISION,
            SourceClass::DebugInformation => wire::SourceClass::SOURCE_CLASS_DEBUG_INFORMATION,
            SourceClass::ImportedSource => wire::SourceClass::SOURCE_CLASS_IMPORTED_SOURCE,
            SourceClass::TypeLibrary => wire::SourceClass::SOURCE_CLASS_TYPE_LIBRARY,
            SourceClass::LibrarySignature => wire::SourceClass::SOURCE_CLASS_LIBRARY_SIGNATURE,
            SourceClass::ForeignImport => wire::SourceClass::SOURCE_CLASS_FOREIGN_IMPORT,
            SourceClass::DynamicObservation => wire::SourceClass::SOURCE_CLASS_DYNAMIC_OBSERVATION,
            SourceClass::BinaryDerivedProof => wire::SourceClass::SOURCE_CLASS_BINARY_DERIVED_PROOF,
            SourceClass::AnalysisHeuristic => wire::SourceClass::SOURCE_CLASS_ANALYSIS_HEURISTIC,
            SourceClass::LlmSuggestion => wire::SourceClass::SOURCE_CLASS_LLM_SUGGESTION,
        }
    }
}
