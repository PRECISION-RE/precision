use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Class of the source a claim comes from; the first class outranks the following ones by default.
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
#[serde(rename_all = "snake_case")]
#[wire(view = SourceClassView)]
#[wire_source(error = SourceClassSourceError, constructed, buffered_error = SourceClassBufferedSourceError)]
pub enum SourceClass {
    /// A user action, or a human acceptance of an LLM claim.
    HumanDecision,
    /// An LLM acting with the LLM as decision origin.
    LlmDecision,
    /// PDB, DWARF, MAP, DBG or COFF symbols.
    DebugInformation,
    /// Imported source and headers, read under the project's compiler profile.
    ImportedSource,
    /// A type library.
    TypeLibrary,
    /// A library signature.
    LibrarySignature,
    /// An import from another tool, carrying that tool's user or automatic tag.
    ForeignImport,
    /// A dynamic observation.
    DynamicObservation,
    /// An analysis result that follows from the bytes and the loader.
    BinaryDerivedProof,
    /// An analysis heuristic.
    AnalysisHeuristic,
    /// A suggestion by an LLM, not yet accepted.
    LlmSuggestion,
}

impl SourceClass {
    /// Byte-derived proof or heuristic reproducible by an analysis pass.
    #[must_use]
    pub const fn is_reproducible_analysis(self) -> bool {
        matches!(self, Self::BinaryDerivedProof | Self::AnalysisHeuristic)
    }

    /// Every class, in declaration order.
    pub const ALL: [Self; 11] = [
        Self::HumanDecision,
        Self::LlmDecision,
        Self::DebugInformation,
        Self::ImportedSource,
        Self::TypeLibrary,
        Self::LibrarySignature,
        Self::ForeignImport,
        Self::DynamicObservation,
        Self::BinaryDerivedProof,
        Self::AnalysisHeuristic,
        Self::LlmSuggestion,
    ];

    /// Snake-case name of the class, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::HumanDecision => "human_decision",
            Self::LlmDecision => "llm_decision",
            Self::DebugInformation => "debug_information",
            Self::ImportedSource => "imported_source",
            Self::TypeLibrary => "type_library",
            Self::LibrarySignature => "library_signature",
            Self::ForeignImport => "foreign_import",
            Self::DynamicObservation => "dynamic_observation",
            Self::BinaryDerivedProof => "binary_derived_proof",
            Self::AnalysisHeuristic => "analysis_heuristic",
            Self::LlmSuggestion => "llm_suggestion",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SourceClass;

    #[test]
    fn only_analysis_classes_are_automatically_recomputed() {
        let reproducible: Vec<_> = SourceClass::ALL
            .into_iter()
            .filter(|class| class.is_reproducible_analysis())
            .collect();
        assert_eq!(
            reproducible,
            [
                SourceClass::BinaryDerivedProof,
                SourceClass::AnalysisHeuristic
            ]
        );
    }

    #[test]
    fn the_name_of_each_class_matches_its_serialised_form() {
        for class in SourceClass::ALL {
            assert_eq!(
                serde_json::to_string(&class).unwrap(),
                format!("\"{}\"", class.name())
            );
        }
    }

    #[test]
    fn the_human_decision_orders_before_every_other_class() {
        assert!(
            SourceClass::ALL
                .iter()
                .skip(1)
                .all(|class| SourceClass::HumanDecision < *class)
        );
    }
}
