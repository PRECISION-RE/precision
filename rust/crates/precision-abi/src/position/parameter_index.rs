use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Zero-based parameter identity within a function prototype.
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
#[serde(transparent)]
#[wire(view = ParameterIndexView)]
#[wire_source(error = ParameterIndexSourceError, constructed, buffered_error = ParameterIndexBufferedSourceError)]
pub struct ParameterIndex(u32);

impl ParameterIndex {
    /// Zero-based position without an imposed prototype-arity limit.
    #[must_use]
    pub const fn new(index: u32) -> Self {
        Self(index)
    }
    /// Zero-based position.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn index_preserves_the_entire_position_domain() {
        for index in [0, 1, u32::MAX] {
            let position = ParameterIndex::new(index);
            assert_eq!(position.get(), index);
            assert_eq!(
                serde_json::from_str::<ParameterIndex>(&serde_json::to_string(&position).unwrap())
                    .unwrap(),
                position
            );
        }
        for invalid in ["-1", "4294967296"] {
            assert!(serde_json::from_str::<ParameterIndex>(invalid).is_err());
        }
    }
}
