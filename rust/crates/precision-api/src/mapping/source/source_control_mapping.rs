use crate::RequestValidation;
use crate::mapping::{
    PolicyInputMapping, PolicyMapping, fact_metadata_mapping::FactMetadataMapping,
    input_validation::InputValidation, tracked_attribution_mapping::TrackedAttributionMapping,
};
use connectrpc::ConnectError;
use precision_claims::{
    ProducerName, ProducerVersion, SourceActivation, SourceActivationOverride, SourceSelector,
};
use precision_contract::precision::annotation::v1 as wire;

/// Lossless retained source controls and checked request selectors.
#[derive(Debug, Clone, Copy)]
pub struct SourceControlMapping;
impl SourceControlMapping {
    /// Exact source filters, preserving absent wildcard filters.
    #[must_use]
    pub fn selector(selector: &SourceSelector) -> wire::SourceSelector {
        wire::SourceSelector {
            source: FactMetadataMapping::source_class(selector.source()).into(),
            producer: selector.producer().map(ToString::to_string),
            version: selector.version().map(ToString::to_string),
            target: selector
                .target()
                .map(|target| PolicyMapping::target(*target))
                .into(),
            ..Default::default()
        }
    }

    /// Checked source identity and complete fact scope.
    ///
    /// # Errors
    /// Unknown source classes, malformed scopes and invalid bounded texts yield `invalid_argument`.
    pub fn parse_selector(selector: &wire::SourceSelector) -> Result<SourceSelector, ConnectError> {
        RequestValidation::check(selector)?;
        Ok(SourceSelector::builder()
            .source(FactMetadataMapping::parse_source(selector.source)?)
            .maybe_producer(
                selector
                    .producer
                    .as_deref()
                    .map(ProducerName::new)
                    .transpose()
                    .map_err(InputValidation::of)?,
            )
            .maybe_version(
                selector
                    .version
                    .as_deref()
                    .map(ProducerVersion::new)
                    .transpose()
                    .map_err(InputValidation::of)?,
            )
            .maybe_target(
                selector
                    .target
                    .as_option()
                    .map(PolicyInputMapping::target)
                    .transpose()?,
            )
            .build())
    }

    /// Typed activation preserving both explicit states.
    #[must_use]
    pub const fn activation(activation: SourceActivation) -> wire::SourceActivation {
        match activation {
            SourceActivation::Enabled => wire::SourceActivation::SOURCE_ACTIVATION_ENABLED,
            SourceActivation::Disabled => wire::SourceActivation::SOURCE_ACTIVATION_DISABLED,
        }
    }

    /// Required activation decision without an implicit unspecified state.
    ///
    /// # Errors
    /// Unknown and unspecified values yield `invalid_argument`.
    pub fn parse_activation(
        activation: buffa::EnumValue<wire::SourceActivation>,
    ) -> Result<SourceActivation, ConnectError> {
        match activation.as_known() {
            Some(wire::SourceActivation::SOURCE_ACTIVATION_ENABLED) => {
                Ok(SourceActivation::Enabled)
            }
            Some(wire::SourceActivation::SOURCE_ACTIVATION_DISABLED) => {
                Ok(SourceActivation::Disabled)
            }
            Some(wire::SourceActivation::SOURCE_ACTIVATION_UNSPECIFIED) | None => {
                Err(InputValidation::enumeration("source.activation"))
            }
        }
    }

    /// Original attributed decision retained in policy history.
    #[must_use]
    pub fn override_record(entry: &SourceActivationOverride) -> wire::SourceActivationOverride {
        wire::SourceActivationOverride {
            selector: Self::selector(entry.selector()).into(),
            activation: Self::activation(entry.activation()).into(),
            decided_by: TrackedAttributionMapping::attribution(entry.decided_by()).into(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_claims::{FactKind, OverrideTarget, SourceClass};

    #[test]
    fn every_source_selector_and_explicit_activation_round_trips_through_protojson() {
        for source in SourceClass::ALL {
            for detailed in [false, true] {
                let selector = SourceSelector::builder()
                    .source(source)
                    .maybe_producer(detailed.then(|| ProducerName::new("parser").unwrap()))
                    .maybe_version(detailed.then(|| ProducerVersion::new("exact-version").unwrap()))
                    .maybe_target(detailed.then_some(OverrideTarget::Kind {
                        kind: FactKind::DataType,
                    }))
                    .build();
                let wire = SourceControlMapping::selector(&selector);
                let decoded = serde_json::from_value::<wire::SourceSelector>(
                    serde_json::to_value(&wire).unwrap(),
                )
                .unwrap();
                assert_eq!(
                    SourceControlMapping::parse_selector(&decoded).unwrap(),
                    selector
                );
                assert_eq!(wire.producer.is_some(), detailed);
                assert_eq!(wire.version.is_some(), detailed);
                assert_eq!(wire.target.as_option().is_some(), detailed);
            }
        }
        for activation in [SourceActivation::Enabled, SourceActivation::Disabled] {
            assert_eq!(
                SourceControlMapping::parse_activation(
                    SourceControlMapping::activation(activation).into()
                )
                .unwrap(),
                activation
            );
        }
        assert!(
            SourceControlMapping::parse_activation(
                wire::SourceActivation::SOURCE_ACTIVATION_UNSPECIFIED.into()
            )
            .is_err()
        );
        assert!(SourceControlMapping::parse_selector(&wire::SourceSelector::default()).is_err());
    }
}
