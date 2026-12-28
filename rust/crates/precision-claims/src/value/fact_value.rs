use super::reference::ReferenceAssertion;
use super::set::SetAssertion;
use super::switch::SwitchLayout;
use precision_binary_model::StageAddress;
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

use super::comment_text::CommentText;
use super::function::FunctionBody;
use super::name_role::NameRole;
use super::return_behavior::ReturnBehavior;
use super::symbol_name::SymbolName;
use crate::facts::FactKind;

/// Value a claim asserts; the variant is the kind of the fact.
#[derive(
    Debug,
    Clone,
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
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = FactValueView)]
#[wire_source(error = FactValueSourceError, constructed, borrowed, buffered_error = FactValueBufferedSourceError)]
pub enum FactValue {
    /// Independently resolved data assignment or type-definition property.
    DataType {
        /// Semantic assertion and its independent property identity.
        assertion: super::DataTypeAssertion,
    },
    /// Independently resolved address-bound prototype component.
    Prototype {
        /// Parameter, output, function type or parameter-list assertion.
        assertion: super::PrototypeAssertion,
    },
    /// One independently arbitrated calling-convention component.
    CallingConvention {
        /// Label, parameter/output storage or callee cleanup.
        assertion: super::ConventionAssertion,
    },
    /// Storage and interpretation of the table used by one dispatch.
    SwitchLayout {
        /// Validated complete-entry storage and address encoding.
        layout: SwitchLayout,
    },
    /// Destinations asserted at one switch dispatch.
    SwitchTargets {
        /// Known destinations and whether the set is complete.
        targets: SetAssertion<StageAddress>,
    },
    /// Explicit membership of one typed reference.
    CrossReferences {
        /// Independent addition or removal, without a completeness assertion.
        assertion: ReferenceAssertion,
    },
    /// Destinations asserted at one call site.
    CallTargets {
        /// Known members and whether they form a complete set.
        targets: SetAssertion<StageAddress>,
    },
    /// A name for the element.
    Name {
        /// The name.
        name: SymbolName,
        /// Whether the name competes to be primary or is an alias.
        role: NameRole,
    },
    /// A comment on the element.
    Comment {
        /// The comment.
        text: CommentText,
    },
    /// Byte coverage asserted for the function at its entry.
    FunctionBoundaries {
        /// Canonical discontiguous coverage.
        body: FunctionBody,
    },
    /// Whether the function can return to its caller.
    NoReturn {
        /// Asserted return property.
        behavior: ReturnBehavior,
    },
}

impl FactValue {
    /// Component of the fact independently asserted by this value.
    #[must_use]
    pub const fn component(&self) -> Option<crate::FactComponent> {
        match self {
            Self::CallingConvention { assertion } => assertion.fact_component(),
            Self::DataType { assertion } => assertion.fact_component(),
            Self::Prototype { assertion } => assertion.fact_component(),
            Self::SwitchLayout { .. }
            | Self::SwitchTargets { .. }
            | Self::CrossReferences { .. }
            | Self::CallTargets { .. }
            | Self::Name { .. }
            | Self::Comment { .. }
            | Self::FunctionBoundaries { .. }
            | Self::NoReturn { .. } => None,
        }
    }

    /// Kind of fact the value belongs to.
    #[must_use]
    pub const fn kind(&self) -> FactKind {
        match self {
            Self::CallingConvention { .. } => FactKind::CallingConvention,
            Self::DataType { .. } => FactKind::DataType,
            Self::Prototype { .. } => FactKind::Prototype,
            Self::SwitchLayout { .. } => FactKind::SwitchLayout,
            Self::SwitchTargets { .. } => FactKind::SwitchTargets,
            Self::CrossReferences { .. } => FactKind::CrossReferences,
            Self::CallTargets { .. } => FactKind::CallTargets,
            Self::Name { .. } => FactKind::Name,
            Self::Comment { .. } => FactKind::Comment,
            Self::NoReturn { .. } => FactKind::NoReturn,
            Self::FunctionBoundaries { .. } => FactKind::FunctionBoundaries,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CommentText, FactKind, FactValue, NameRole, SymbolName};

    #[test]
    fn each_variant_belongs_to_its_kind() {
        let name = FactValue::Name {
            name: SymbolName::new("main").unwrap(),
            role: NameRole::Primary,
        };
        let comment = FactValue::Comment {
            text: CommentText::new("entry").unwrap(),
        };
        assert_eq!(name.kind(), FactKind::Name);
        assert_eq!(comment.kind(), FactKind::Comment);
    }

    #[test]
    fn serialises_the_kind_beside_the_fields() {
        let name = FactValue::Name {
            name: SymbolName::new("main").unwrap(),
            role: NameRole::Alias,
        };
        assert_eq!(
            serde_json::to_string(&name).unwrap(),
            r#"{"kind":"name","name":"main","role":"alias"}"#
        );
    }

    #[test]
    fn a_comment_may_span_lines_and_a_name_may_not() {
        assert!(CommentText::new("first\nsecond").is_ok());
        assert!(SymbolName::new("first\nsecond").is_err());
    }

    #[test]
    fn deserialisation_refuses_an_unknown_field() {
        let json = r#"{"kind":"comment","text":"entry","extra":1}"#;
        assert!(serde_json::from_str::<FactValue>(json).is_err());
    }
}
