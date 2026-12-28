use serde::{Deserialize, Serialize};

/// Encoded exception state; minus one denotes the blank state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExceptionState(i32);

impl ExceptionState {
    /// Preserve an encoded state without asserting its containing map's validity.
    #[must_use]
    pub const fn new(value: i32) -> Self {
        Self(value)
    }

    /// Encoded signed state value.
    #[must_use]
    pub const fn get(self) -> i32 {
        self.0
    }
}
