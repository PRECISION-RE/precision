use std::fmt;

use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Kind of fact a claim asserts about an element.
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
#[wire(view = FactKindView)]
#[wire_source(error = FactKindSourceError, constructed, buffered_error = FactKindBufferedSourceError)]
pub enum FactKind {
    /// The name of the element: one primary name and its aliases.
    Name,
    /// A comment on the element: every comment is kept.
    Comment,
    /// Whether a function can return to its caller.
    NoReturn,
    /// Discontiguous byte coverage of a function at its entry.
    FunctionBoundaries,
    /// Possible destinations at one call site, with optional completeness evidence.
    CallTargets,
    /// Typed references originating at one element.
    CrossReferences,
    /// Storage and interpretation of one indirect branch table.
    SwitchLayout,
    /// Possible destinations at one indexed branch.
    SwitchTargets,
    /// Parameter/output storage, stack cleanup and descriptive convention labels.
    CallingConvention,
    /// Address-bound function type and prototype components.
    Prototype,
    /// Data assignments and independent semantic type definitions.
    DataType,
}

impl FactKind {
    /// Whether the fact requires an address in a binary image.
    #[must_use]
    pub const fn requires_address(self) -> bool {
        match self {
            Self::Name | Self::Comment | Self::CallingConvention | Self::DataType => false,
            Self::Prototype
            | Self::NoReturn
            | Self::FunctionBoundaries
            | Self::CallTargets
            | Self::CrossReferences
            | Self::SwitchLayout
            | Self::SwitchTargets => true,
        }
    }

    /// Every kind.
    pub const ALL: [Self; 11] = [
        Self::Name,
        Self::Comment,
        Self::NoReturn,
        Self::FunctionBoundaries,
        Self::CallTargets,
        Self::CrossReferences,
        Self::SwitchLayout,
        Self::SwitchTargets,
        Self::CallingConvention,
        Self::Prototype,
        Self::DataType,
    ];

    /// Snake-case name of the kind, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Comment => "comment",
            Self::NoReturn => "no_return",
            Self::FunctionBoundaries => "function_boundaries",
            Self::CallTargets => "call_targets",
            Self::CrossReferences => "cross_references",
            Self::SwitchLayout => "switch_layout",
            Self::SwitchTargets => "switch_targets",
            Self::CallingConvention => "calling_convention",
            Self::Prototype => "prototype",
            Self::DataType => "data_type",
        }
    }
}

impl fmt::Display for FactKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::FactKind;

    #[test]
    fn the_name_of_each_kind_matches_its_serialised_form() {
        for kind in FactKind::ALL {
            assert_eq!(
                serde_json::to_string(&kind).unwrap(),
                format!("\"{}\"", kind.name())
            );
        }
    }
}
