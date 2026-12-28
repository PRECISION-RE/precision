use super::combiner::Combiner;
use super::kind_policy::KindPolicy;
use super::rank_entry::RankEntry;
use crate::provenance::{EvidenceClass, SourceClass};

/// Default policy of names: one primary name, the others kept as aliases.
///
/// The order is the one decided for names: human decision, exact debug information, binary-derived
/// proof, exact library signature, re-anchored debug information, user-tagged foreign import, LLM
/// decision, analysis heuristic, LLM suggestion. Source classes the order omits give no name.
pub(super) fn default_name_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::PrimaryWithAliases)
        .ranking(vec![
            RankEntry::any(SourceClass::HumanDecision),
            RankEntry::only()
                .source(SourceClass::DebugInformation)
                .evidence(EvidenceClass::Exact)
                .build(),
            RankEntry::any(SourceClass::BinaryDerivedProof),
            RankEntry::only()
                .source(SourceClass::LibrarySignature)
                .evidence(EvidenceClass::Exact)
                .build(),
            RankEntry::only()
                .source(SourceClass::DebugInformation)
                .evidence(EvidenceClass::Reanchored)
                .build(),
            RankEntry::any(SourceClass::ForeignImport),
            RankEntry::any(SourceClass::LlmDecision),
            RankEntry::any(SourceClass::AnalysisHeuristic),
            RankEntry::any(SourceClass::LlmSuggestion),
        ])
        .build()
}

/// Default policy of comments: every comment is kept, the human comments first, then by source class.
pub(super) fn default_comment_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::KeepAll)
        .ranking(SourceClass::ALL.map(RankEntry::any).to_vec())
        .build()
}

/// Return-property priorities; dynamic assertions participate only as return refutations.
pub(super) fn default_no_return_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::RefutableReturn)
        .ranking(NO_RETURN_RANKING.to_vec())
        .build()
}

const NO_RETURN_RANKING: &[RankEntry] = &[
    RankEntry::any(SourceClass::HumanDecision),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::ImportedSource),
    RankEntry::any(SourceClass::TypeLibrary),
    RankEntry::only()
        .source(SourceClass::LibrarySignature)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::DynamicObservation),
    RankEntry::any(SourceClass::BinaryDerivedProof),
    RankEntry::any(SourceClass::LlmDecision),
    RankEntry::any(SourceClass::AnalysisHeuristic),
    RankEntry::any(SourceClass::LlmSuggestion),
];

/// Default extension fields are absent from the canonical project policy.
pub(super) fn is_default_no_return_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::RefutableReturn && policy.ranking() == NO_RETURN_RANKING
}

/// Function-boundary priorities with exact foreign imports and re-anchored debug evidence.
pub(super) fn default_boundary_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(BOUNDARY_RANKING.to_vec())
        .build()
}

const BOUNDARY_RANKING: &[RankEntry] = &[
    RankEntry::any(SourceClass::HumanDecision),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::BinaryDerivedProof),
    RankEntry::any(SourceClass::DynamicObservation),
    RankEntry::only()
        .source(SourceClass::LibrarySignature)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::only()
        .source(SourceClass::ForeignImport)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Reanchored)
        .build(),
    RankEntry::any(SourceClass::LlmDecision),
    RankEntry::any(SourceClass::AnalysisHeuristic),
    RankEntry::any(SourceClass::LlmSuggestion),
];

/// Default boundary policies are omitted from canonical project records.
pub(super) fn is_default_boundary_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::PickOne && policy.ranking() == BOUNDARY_RANKING
}

/// Call-target priorities; observations contribute members but never certify a closed set.
pub(super) fn default_call_target_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::ProvenanceUnion)
        .ranking(CALL_TARGET_RANKING.to_vec())
        .build()
}

const CALL_TARGET_RANKING: &[RankEntry] = &[
    RankEntry::any(SourceClass::HumanDecision),
    RankEntry::any(SourceClass::DynamicObservation),
    RankEntry::any(SourceClass::BinaryDerivedProof),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::AnalysisHeuristic),
    RankEntry::any(SourceClass::LlmDecision),
    RankEntry::any(SourceClass::LlmSuggestion),
];

/// Default target policies are omitted from canonical project records.
pub(super) fn is_default_call_target_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::ProvenanceUnion && policy.ranking() == CALL_TARGET_RANKING
}

/// Reference priorities; only human decisions may remove individual edges.
pub(super) fn default_reference_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::ProvenanceUnion)
        .ranking(REFERENCE_RANKING.to_vec())
        .build()
}

const REFERENCE_RANKING: &[RankEntry] = &[
    RankEntry::any(SourceClass::HumanDecision),
    RankEntry::any(SourceClass::BinaryDerivedProof),
    RankEntry::any(SourceClass::DynamicObservation),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::ForeignImport),
];

/// Default reference policies are omitted from canonical project records.
pub(super) fn is_default_reference_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::ProvenanceUnion && policy.ranking() == REFERENCE_RANKING
}

/// Ordered source classes shared by switch layouts and destination membership.
const SWITCH_RANKING: &[RankEntry] = &[
    RankEntry::any(SourceClass::HumanDecision),
    RankEntry::any(SourceClass::BinaryDerivedProof),
    RankEntry::any(SourceClass::DynamicObservation),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::AnalysisHeuristic),
    RankEntry::any(SourceClass::LlmDecision),
    RankEntry::any(SourceClass::LlmSuggestion),
];
/// Switch-layout priorities for one table interpretation.
pub(super) fn default_switch_layout_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(SWITCH_RANKING.to_vec())
        .build()
}
/// Switch destinations combine independently of the selected table layout.
pub(super) fn default_switch_target_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::ProvenanceUnion)
        .ranking(SWITCH_RANKING.to_vec())
        .build()
}
/// Default layout policies are omitted from canonical project records.
pub(super) fn is_default_switch_layout_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::PickOne && policy.ranking() == SWITCH_RANKING
}
/// Default switch-target policies are omitted from canonical project records.
pub(super) fn is_default_switch_target_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::ProvenanceUnion && policy.ranking() == SWITCH_RANKING
}

/// Calling-convention priorities with byte proofs before imported declarations.
pub(super) fn default_convention_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(CONVENTION_RANKING.to_vec())
        .build()
}

const CONVENTION_RANKING: &[RankEntry] = &[
    RankEntry::any(SourceClass::HumanDecision),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::BinaryDerivedProof),
    RankEntry::any(SourceClass::ImportedSource),
    RankEntry::only()
        .source(SourceClass::LibrarySignature)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::TypeLibrary),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Reanchored)
        .build(),
    RankEntry::any(SourceClass::ForeignImport),
    RankEntry::any(SourceClass::LlmDecision),
    RankEntry::any(SourceClass::AnalysisHeuristic),
    RankEntry::any(SourceClass::LlmSuggestion),
];
/// Default convention policies are absent from canonical project records.
pub(super) fn is_default_convention_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::PickOne && policy.ranking() == CONVENTION_RANKING
}

/// Data declarations; unanchored debug information applies only to independent definitions.
pub(super) fn default_data_type_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(DATA_TYPE_RANKING.to_vec())
        .build()
}

const DATA_TYPE_RANKING: &[RankEntry] = &[
    RankEntry::any(SourceClass::HumanDecision),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::ImportedSource),
    RankEntry::any(SourceClass::TypeLibrary),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Unanchored)
        .build(),
    RankEntry::any(SourceClass::ForeignImport),
    RankEntry::any(SourceClass::LlmDecision),
    RankEntry::any(SourceClass::AnalysisHeuristic),
    RankEntry::any(SourceClass::LlmSuggestion),
];
/// Default data policies preserve existing canonical manifest bytes.
pub(super) fn is_default_data_type_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::PickOne && policy.ranking() == DATA_TYPE_RANKING
}
/// Address-bound type and prototype priorities with anchored debug evidence.
pub(super) fn default_prototype_policy() -> KindPolicy {
    KindPolicy::builder()
        .combiner(Combiner::PickOne)
        .ranking(PROTOTYPE_RANKING.to_vec())
        .build()
}

const PROTOTYPE_RANKING: &[RankEntry] = &[
    RankEntry::any(SourceClass::HumanDecision),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::any(SourceClass::ImportedSource),
    RankEntry::any(SourceClass::TypeLibrary),
    RankEntry::only()
        .source(SourceClass::LibrarySignature)
        .evidence(EvidenceClass::Exact)
        .build(),
    RankEntry::only()
        .source(SourceClass::DebugInformation)
        .evidence(EvidenceClass::Reanchored)
        .build(),
    RankEntry::any(SourceClass::ForeignImport),
    RankEntry::any(SourceClass::LlmDecision),
    RankEntry::any(SourceClass::AnalysisHeuristic),
    RankEntry::any(SourceClass::LlmSuggestion),
];
/// Default prototype policies preserve existing canonical manifest bytes.
pub(super) fn is_default_prototype_policy(policy: &KindPolicy) -> bool {
    policy.combiner() == Combiner::PickOne && policy.ranking() == PROTOTYPE_RANKING
}

#[cfg(test)]
mod tests {
    use super::{default_comment_policy, default_name_policy};
    use crate::policies::Combiner;
    use crate::provenance::{EvidenceClass, SourceClass};

    #[test]
    fn default_omission_requires_the_exact_combiner_and_ranking() {
        type Case = (fn() -> super::KindPolicy, fn(&super::KindPolicy) -> bool);
        let cases: &[Case] = &[
            (
                super::default_no_return_policy,
                super::is_default_no_return_policy,
            ),
            (
                super::default_boundary_policy,
                super::is_default_boundary_policy,
            ),
            (
                super::default_call_target_policy,
                super::is_default_call_target_policy,
            ),
            (
                super::default_reference_policy,
                super::is_default_reference_policy,
            ),
            (
                super::default_switch_layout_policy,
                super::is_default_switch_layout_policy,
            ),
            (
                super::default_switch_target_policy,
                super::is_default_switch_target_policy,
            ),
            (
                super::default_convention_policy,
                super::is_default_convention_policy,
            ),
            (
                super::default_data_type_policy,
                super::is_default_data_type_policy,
            ),
            (
                super::default_prototype_policy,
                super::is_default_prototype_policy,
            ),
        ];
        for (make_default, is_default) in cases {
            let policy = make_default();
            assert!(is_default(&policy));
            let different_combiner = super::KindPolicy::builder()
                .combiner(Combiner::KeepAll)
                .ranking(policy.ranking().to_vec())
                .build();
            assert!(!is_default(&different_combiner));
            let mut ranking = policy.ranking().to_vec();
            ranking.reverse();
            let different_ranking = super::KindPolicy::builder()
                .combiner(policy.combiner())
                .ranking(ranking)
                .build();
            assert!(!is_default(&different_ranking));
        }
    }

    #[test]
    fn the_default_name_policy_picks_a_primary_name() {
        assert_eq!(
            default_name_policy().combiner(),
            Combiner::PrimaryWithAliases
        );
    }

    #[test]
    fn exact_debug_information_outranks_a_library_signature_which_outranks_a_heuristic() {
        let policy = default_name_policy();
        let debug = policy.rank_of(SourceClass::DebugInformation, EvidenceClass::Exact);
        let signature = policy.rank_of(SourceClass::LibrarySignature, EvidenceClass::Exact);
        let heuristic = policy.rank_of(SourceClass::AnalysisHeuristic, EvidenceClass::Unanchored);
        assert!(debug < signature && signature < heuristic);
    }

    #[test]
    fn an_llm_decision_outranks_a_heuristic_and_yields_to_a_foreign_import() {
        let policy = default_name_policy();
        let llm = policy.rank_of(SourceClass::LlmDecision, EvidenceClass::Unanchored);
        let heuristic = policy.rank_of(SourceClass::AnalysisHeuristic, EvidenceClass::Unanchored);
        let foreign = policy.rank_of(SourceClass::ForeignImport, EvidenceClass::Unanchored);
        assert!(foreign < llm && llm < heuristic);
    }

    #[test]
    fn an_inexact_library_signature_gives_no_name() {
        assert_eq!(
            default_name_policy().rank_of(SourceClass::LibrarySignature, EvidenceClass::Reanchored),
            None
        );
    }

    #[test]
    fn the_default_comment_policy_keeps_the_comments_of_every_source_class() {
        let policy = default_comment_policy();
        assert_eq!(policy.combiner(), Combiner::KeepAll);
        for class in SourceClass::ALL {
            assert!(policy.rank_of(class, EvidenceClass::Unanchored).is_some());
        }
    }
    #[test]
    fn return_priorities_and_applicability_match_the_decided_row() {
        let policy = super::default_no_return_policy();
        let row = [
            SourceClass::DebugInformation,
            SourceClass::ImportedSource,
            SourceClass::TypeLibrary,
            SourceClass::LibrarySignature,
            SourceClass::DynamicObservation,
            SourceClass::BinaryDerivedProof,
            SourceClass::LlmDecision,
            SourceClass::AnalysisHeuristic,
            SourceClass::LlmSuggestion,
        ];
        for pair in row.windows(2) {
            assert!(
                policy.rank_of(pair[0], EvidenceClass::Exact)
                    < policy.rank_of(pair[1], EvidenceClass::Exact)
            );
        }
        assert_eq!(
            policy.rank_of(SourceClass::ForeignImport, EvidenceClass::Exact),
            None
        );
        assert_eq!(
            policy.rank_of(SourceClass::DebugInformation, EvidenceClass::Reanchored),
            None
        );
        assert_eq!(
            policy.rank_of(SourceClass::LibrarySignature, EvidenceClass::Unanchored),
            None
        );
    }
    #[test]
    fn call_target_row_ranks_every_decided_source_and_excludes_other_sources() {
        use super::default_call_target_policy;
        use crate::policies::Rank;
        let policy = default_call_target_policy();
        let ordered = [
            SourceClass::HumanDecision,
            SourceClass::DynamicObservation,
            SourceClass::BinaryDerivedProof,
            SourceClass::DebugInformation,
            SourceClass::AnalysisHeuristic,
            SourceClass::LlmDecision,
            SourceClass::LlmSuggestion,
        ];
        for (position, source) in ordered.into_iter().enumerate() {
            let rank = policy.rank_of(source, EvidenceClass::Exact).unwrap();
            let expected = if source == SourceClass::HumanDecision {
                Rank::Pinned
            } else {
                Rank::Listed(position)
            };
            assert_eq!(rank, expected);
        }
        for source in [
            SourceClass::ImportedSource,
            SourceClass::TypeLibrary,
            SourceClass::LibrarySignature,
            SourceClass::ForeignImport,
        ] {
            assert_eq!(policy.rank_of(source, EvidenceClass::Exact), None);
        }
        assert_eq!(
            policy.rank_of(SourceClass::DebugInformation, EvidenceClass::Reanchored),
            None
        );
        assert_eq!(
            policy.rank_of(SourceClass::DebugInformation, EvidenceClass::Unanchored),
            None
        );
    }
}
