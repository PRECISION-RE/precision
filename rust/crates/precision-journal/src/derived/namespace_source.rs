use serde::{Deserialize, Serialize};

/// Independently validated production role selected by namespace inspection.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(rename_all = "snake_case")]
#[wire(view = NamespaceSourceView)]
pub enum NamespaceSource {
    /// Latest admitted observed output, including a pending divergent candidate.
    #[default]
    Observed,
    /// Exact retained confirmed baseline, when independently available.
    Confirmed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspection_defaults_to_observed_and_keeps_confirmed_explicit() {
        assert_eq!(NamespaceSource::default(), NamespaceSource::Observed);
        for (source, text) in [
            (NamespaceSource::Observed, "\"observed\""),
            (NamespaceSource::Confirmed, "\"confirmed\""),
        ] {
            assert_eq!(serde_json::to_string(&source).unwrap(), text);
            assert_eq!(
                serde_json::from_str::<NamespaceSource>(text).unwrap(),
                source
            );
        }
    }
}
