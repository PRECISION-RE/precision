use serde::{Deserialize, Serialize};

/// Whether matching retained source assertions participate in arbitration.
#[derive(
    Debug,
    Default,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = SourceActivationView)]
pub enum SourceActivation {
    /// Source assertions remain subject to ordinary image applicability and ranking.
    #[default]
    Enabled,
    /// Source assertions remain retained without contributing values or constraints.
    Disabled,
}

#[cfg(test)]
mod tests {
    use super::SourceActivation;

    #[test]
    fn activation_defaults_to_enabled_and_has_exact_typed_serialization() {
        assert_eq!(SourceActivation::default(), SourceActivation::Enabled);
        for (state, text) in [
            (SourceActivation::Enabled, "enabled"),
            (SourceActivation::Disabled, "disabled"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), text);
            assert_eq!(
                serde_json::from_value::<SourceActivation>(serde_json::json!(text)).unwrap(),
                state
            );
        }
        assert!(serde_json::from_str::<SourceActivation>("true").is_err());
    }
}
