use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

/// Exact content identity of an immutable captured external semantic input.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[wire(view = FrozenInputIdentityView)]
#[wire_source(error = FrozenInputIdentitySourceError)]
pub struct FrozenInputIdentity(InputIdentity);

impl FrozenInputIdentity {
    /// Exact captured content digest.
    #[must_use]
    pub const fn identity(self) -> InputIdentity {
        self.0
    }

    /// Identifies captured bytes retained unchanged for every provider invocation.
    pub fn of_content(bytes: &[u8]) -> Self {
        Self(InputIdentity::of_content(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::FrozenInputIdentity;

    #[test]
    fn captured_content_changes_the_identity() {
        assert_eq!(
            FrozenInputIdentity::of_content(b"a").identity(),
            precision_binary_model::InputIdentity::of_content(b"a")
        );
        assert_eq!(
            FrozenInputIdentity::of_content(b"a"),
            FrozenInputIdentity::of_content(b"a")
        );
        assert_ne!(
            FrozenInputIdentity::of_content(b"a"),
            FrozenInputIdentity::of_content(b"b")
        );
    }
}
