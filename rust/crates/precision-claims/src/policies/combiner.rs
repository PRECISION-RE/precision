use serde::{Deserialize, Serialize};

use crate::facts::FactKind;

/// How the claims of one fact slot combine into its effective value.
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
    precision_wire_model_derive::WireModel,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = CombinerView)]
pub enum Combiner {
    /// One primary name wins; the other names stay as aliases.
    PrimaryWithAliases,
    /// Every claim is kept, grouped by source class.
    KeepAll,
    /// One return property wins; an applicable return observation refutes automatic non-return.
    RefutableReturn,
    /// One scalar value wins; equal evidence leaves competing values unresolved.
    PickOne,
    /// Members combine with provenance; closed sets constrain unnamed members.
    ProvenanceUnion,
}

impl Combiner {
    /// Snake-case name of the combiner, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PrimaryWithAliases => "primary_with_aliases",
            Self::KeepAll => "keep_all",
            Self::RefutableReturn => "refutable_return",
            Self::PickOne => "pick_one",
            Self::ProvenanceUnion => "provenance_union",
        }
    }

    /// Whether the combiner can combine claims of `kind`.
    #[must_use]
    pub const fn suits(self, kind: FactKind) -> bool {
        matches!(
            (self, kind),
            (Self::PrimaryWithAliases, FactKind::Name)
                | (Self::KeepAll, FactKind::Comment)
                | (Self::RefutableReturn, FactKind::NoReturn)
                | (
                    Self::PickOne,
                    FactKind::FunctionBoundaries
                        | FactKind::SwitchLayout
                        | FactKind::CallingConvention
                        | FactKind::DataType
                        | FactKind::Prototype
                )
                | (
                    Self::ProvenanceUnion,
                    FactKind::CallTargets | FactKind::CrossReferences | FactKind::SwitchTargets
                )
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Combiner;
    use crate::facts::FactKind;

    #[test]
    fn combiners_cover_exactly_their_supported_value_kinds() {
        for (combiner, expected) in [
            (Combiner::PrimaryWithAliases, vec![FactKind::Name]),
            (Combiner::KeepAll, vec![FactKind::Comment]),
            (Combiner::RefutableReturn, vec![FactKind::NoReturn]),
            (
                Combiner::PickOne,
                vec![
                    FactKind::FunctionBoundaries,
                    FactKind::SwitchLayout,
                    FactKind::CallingConvention,
                    FactKind::Prototype,
                    FactKind::DataType,
                ],
            ),
            (
                Combiner::ProvenanceUnion,
                vec![
                    FactKind::CallTargets,
                    FactKind::CrossReferences,
                    FactKind::SwitchTargets,
                ],
            ),
        ] {
            for kind in FactKind::ALL {
                assert_eq!(combiner.suits(kind), expected.contains(&kind));
            }
        }
    }

    #[test]
    fn the_name_matches_the_serialised_form() {
        for combiner in [
            Combiner::PrimaryWithAliases,
            Combiner::KeepAll,
            Combiner::RefutableReturn,
            Combiner::PickOne,
            Combiner::ProvenanceUnion,
        ] {
            assert_eq!(
                serde_json::to_string(&combiner).unwrap(),
                format!("\"{}\"", combiner.name())
            );
        }
    }
}
