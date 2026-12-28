use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

/// Exact SHA-256 identity of the serialized analyzer request and provider configuration.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[serde(transparent)]
#[wire(view = CacheConfigurationView)]
#[wire_source(error = CacheConfigurationSourceError)]
pub struct CacheConfiguration(InputIdentity);

impl CacheConfiguration {
    /// Exact canonical request and provider digest.
    #[must_use]
    pub const fn identity(self) -> InputIdentity {
        self.0
    }

    /// Configuration identity from its complete serialized bytes.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(InputIdentity::of_content(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configurations_have_exact_checked_digest_identities() {
        let first = CacheConfiguration::of(b"request-a");
        assert_eq!(first.identity(), InputIdentity::of_content(b"request-a"));
        assert_eq!(first, CacheConfiguration::of(b"request-a"));
        assert_ne!(first, CacheConfiguration::of(b"request-b"));
        let bytes = serde_json::to_vec(&first).unwrap();
        assert_eq!(
            serde_json::from_slice::<CacheConfiguration>(&bytes).unwrap(),
            first
        );
        assert!(serde_json::from_str::<CacheConfiguration>("\"short\"").is_err());
    }
}
