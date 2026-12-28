use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Function return property; non-return observations do not establish non-returning behavior.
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
#[wire(view = ReturnBehaviorView)]
#[wire_source(error = ReturnBehaviorSourceError, constructed, buffered_error = ReturnBehaviorBufferedSourceError)]
pub enum ReturnBehavior {
    /// At least one execution can return to its caller.
    Returns,
    /// No execution returns to its caller.
    DoesNotReturn,
}

impl ReturnBehavior {
    /// Stable spelling used in claim identities and serialized values.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Returns => "returns",
            Self::DoesNotReturn => "does_not_return",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ReturnBehavior;

    #[test]
    fn identity_spelling_matches_serialization() {
        for behavior in [ReturnBehavior::Returns, ReturnBehavior::DoesNotReturn] {
            assert_eq!(
                serde_json::to_string(&behavior).unwrap(),
                format!("\"{}\"", behavior.name())
            );
        }
    }
}
