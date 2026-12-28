use precision_binary_model::{ImageStage, InputIdentity};
use precision_types::TypeId;
use precision_wire_model::InlineOrderedSetSource;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::{Element, FactKey, FactKind};

/// Source model for the ordered fact kinds shared by both output scope variants.
pub type FactKindSetSource = InlineOrderedSetSource<FactKind, { FactKind::ALL.len() }>;

/// Declared complete replaceable fact scope, retained even when execution emits no claims.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[serde(tag = "scope", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = OutputScopeView)]
#[wire_source(error = OutputScopeSourceError)]
pub enum OutputScope {
    /// Addressed facts in one exact input interpretation.
    Address {
        /// Exact source bytes.
        input: InputIdentity,
        /// Actual fact image stage.
        stage: ImageStage,
        /// Independently qualified fact kinds.
        #[wire_source(model = FactKindSetSource)]
        kinds: BTreeSet<FactKind>,
    },
    /// Independently scoped semantic types.
    Types {
        /// Exact named semantic subjects.
        types: BTreeSet<TypeId>,
        /// Independently qualified fact kinds.
        #[wire_source(model = FactKindSetSource)]
        kinds: BTreeSet<FactKind>,
    },
}

impl OutputScope {
    /// Whether this producer may replace the exact independently resolved fact slot.
    #[must_use]
    pub fn contains(&self, fact: FactKey) -> bool {
        match self {
            Self::Address {
                input,
                stage,
                kinds,
            } => {
                fact.element().input() == Some(*input)
                    && fact
                        .element()
                        .address()
                        .is_some_and(|address| address.stage() == *stage)
                    && kinds.contains(&fact.kind())
            }
            Self::Types { types, kinds } => {
                matches!(fact.element(), Element::Type { type_id } if types.contains(&type_id))
                    && kinds.contains(&fact.kind())
            }
        }
    }

    /// Whether a complete enumeration intersects the declared output scope.
    #[must_use]
    pub fn intersects(
        &self,
        input: Option<InputIdentity>,
        stage: Option<ImageStage>,
        kind: FactKind,
    ) -> bool {
        match self {
            Self::Address {
                input: held,
                stage: interpretation,
                kinds,
            } => {
                input.is_none_or(|input| input == *held)
                    && stage.is_none_or(|stage| stage == *interpretation)
                    && kinds.contains(&kind)
            }
            Self::Types { types, kinds } => {
                input.is_none() && stage.is_none() && !types.is_empty() && kinds.contains(&kind)
            }
        }
    }
}
