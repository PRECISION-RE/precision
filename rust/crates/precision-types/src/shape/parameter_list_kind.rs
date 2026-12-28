use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Whether a function declaration accepts arguments beyond its fixed parameters.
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
#[wire(view = ParameterListKindView)]
#[wire_source(error = ParameterListKindSourceError, constructed, buffered_error = ParameterListKindBufferedSourceError)]
pub enum ParameterListKind {
    /// Only the declared parameters are accepted.
    Fixed,
    /// Additional arguments follow the declared fixed parameters.
    Variadic,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parameter_list_kinds_do_not_invent_a_value_when_unknown() {
        for kind in [ParameterListKind::Fixed, ParameterListKind::Variadic] {
            let text = serde_json::to_string(&kind).unwrap();
            assert_eq!(
                serde_json::from_str::<ParameterListKind>(&text).unwrap(),
                kind
            );
        }
        assert!(serde_json::from_str::<ParameterListKind>("\"unknown\"").is_err());
    }
}
