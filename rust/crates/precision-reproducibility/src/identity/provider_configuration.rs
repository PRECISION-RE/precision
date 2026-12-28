use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

/// Digest of the provider's complete canonical semantic configuration.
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
#[wire(view = ProviderConfigurationView)]
#[wire_source(error = ProviderConfigurationSourceError)]
pub struct ProviderConfiguration(InputIdentity);

impl ProviderConfiguration {
    /// Exact canonical configuration digest.
    #[must_use]
    pub const fn identity(self) -> InputIdentity {
        self.0
    }

    /// Fingerprints complete serialized configuration without identifying it as a binary input.
    pub fn of_configuration(bytes: &[u8]) -> Self {
        Self(InputIdentity::of_content(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::ProviderConfiguration;

    #[test]
    fn exact_configuration_is_stable_and_changes_are_distinct() {
        assert_eq!(
            ProviderConfiguration::of_configuration(b"{}").identity(),
            precision_binary_model::InputIdentity::of_content(b"{}")
        );
        assert_eq!(
            ProviderConfiguration::of_configuration(b"{}"),
            ProviderConfiguration::of_configuration(b"{}")
        );
        assert_ne!(
            ProviderConfiguration::of_configuration(b"{}"),
            ProviderConfiguration::of_configuration(b"{\"mode\":1}")
        );
    }
}
