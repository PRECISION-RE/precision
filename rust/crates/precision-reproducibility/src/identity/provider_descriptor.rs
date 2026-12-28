use bon::Builder;
use precision_project_format::{
    CanonicalStoredMembers, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    StoredMemberLiteral, StoredObjectModel,
};
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{
    CollectionSourceError, ModelProjectionError, ObjectModelError, Projection,
};
use serde::{Deserialize, Serialize};

use super::{
    ArtifactIdentity, ArtifactIdentityKind, FrozenInputIdentity, ProviderConfiguration,
    ProviderName, ProviderNameKind, ProviderVersion, ProviderVersionKind,
};

/// Complete immutable semantic attestation from the implementation's trusted owner.
///
/// The provider retains these settings and captured inputs for its whole lifetime.
/// Internal memoization may affect performance, but cannot alter output or admission semantics.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Builder,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
    precision_wire_model_derive::WireSource,
)]
#[wire(view = ProviderDescriptorView)]
#[wire_source(error = ProviderDescriptorSourceError)]
pub struct ProviderDescriptor {
    /// Full implementation name.
    pub name: ProviderName,
    /// Exact implementation version.
    pub version: ProviderVersion,
    /// Complete executed implementation discriminator.
    pub artifact: ArtifactIdentity,
    /// Complete canonical semantic configuration digest.
    pub configuration: ProviderConfiguration,
    /// Exact immutable external inputs in their provider-defined semantic order.
    #[builder(default)]
    pub frozen_inputs: Vec<FrozenInputIdentity>,
    /// Semantics version the implementation declares, absent when it declares none.
    ///
    /// A declared version is the semantic identity in place of the exact version and artifact, which stay
    /// realisation facts; a provider declaring none keeps its whole descriptor semantic.
    pub declared_semantics: Option<ProviderVersion>,
}

macro_rules! stored_provider_members {
    ($($index:literal: $name:literal => $project:ident::<$model:ty> => $error:ident),+ $(,)?) => {
        impl StoredObjectModel<6> for ProviderDescriptor {
            const MEMBERS: [&'static str; 6] = [$($name),+];
            const MEMBER_LITERALS: Option<&'static [StoredMemberLiteral; 6]> = Some(&[
                StoredMemberLiteral::bounded_text::<ArtifactIdentityKind>(),
                StoredMemberLiteral::SHA256,
                StoredMemberLiteral::optional_bounded_text::<ProviderVersionKind>(),
                StoredMemberLiteral::EMPTY_ARRAY,
                StoredMemberLiteral::bounded_text::<ProviderNameKind>(),
                StoredMemberLiteral::bounded_text::<ProviderVersionKind>(),
            ]);

            fn project_member<A: ResourceAdmission + ?Sized>(
                members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 6>,
                index: usize,
                mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
            ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
                if index == 1 {
                    let literal_emission = emission.as_mut().map(|(mode, sink)| {
                        let sink: &mut dyn EmissionSink = &mut **sink;
                        (*mode, sink)
                    });
                    if let Some(projected) = members.project_local_sha256_literal(index, literal_emission)? {
                        return Ok(Some(projected));
                    }
                }
                match index {
                    $($index => members.$project::<$model>(index, emission).map_err(|failure|
                        failure.map_domain(|source| ObjectModelError::Members(CollectionSourceError::Element {
                            index,
                            source: ProviderDescriptorSourceError::$error {
                                source: Box::new(ModelProjectionError::Domain { source }),
                            },
                        }))
                    ),)+
                    _ => Ok(None),
                }
            }
        }
    };
}

stored_provider_members! {
    0: "artifact" => project_bounded_text::<ArtifactIdentityKind> => Field2,
    1: "configuration" => project_field::<ProviderConfiguration> => Field3,
    2: "declared_semantics" => project_optional_bounded_text::<ProviderVersionKind> => Field5,
    3: "frozen_inputs" => project_sequence::<FrozenInputIdentity> => Field4,
    4: "name" => project_bounded_text::<ProviderNameKind> => Field0,
    5: "version" => project_bounded_text::<ProviderVersionKind> => Field1,
}

impl ProviderDescriptor {
    /// Attests a compiled implementation with no external semantic inputs.
    ///
    /// `artifact` must cover the actual implementation and its transitive semantic dependencies.
    ///
    /// # Errors
    ///
    /// Refused implementation text or canonical configuration encoding.
    pub fn compiled<T: Serialize>(
        name: &str,
        version: &str,
        artifact: ArtifactIdentity,
        configuration: &T,
    ) -> Result<Self, super::DescriptorError> {
        Ok(Self::builder()
            .name(ProviderName::new(name)?)
            .version(ProviderVersion::new(version)?)
            .artifact(artifact)
            .configuration(ProviderConfiguration::of_configuration(
                &precision_project_format::encode_identity(configuration)?,
            ))
            .build())
    }

    /// Attests a compiled implementation that declares its semantics version, with no external semantic inputs.
    ///
    /// # Errors
    ///
    /// Refused implementation text or canonical configuration encoding.
    pub fn compiled_with_semantics<T: Serialize>(
        name: &str,
        version: &str,
        declared_semantics: &str,
        artifact: ArtifactIdentity,
        configuration: &T,
    ) -> Result<Self, super::DescriptorError> {
        Ok(Self::builder()
            .name(ProviderName::new(name)?)
            .version(ProviderVersion::new(version)?)
            .artifact(artifact)
            .configuration(ProviderConfiguration::of_configuration(
                &precision_project_format::encode_identity(configuration)?,
            ))
            .declared_semantics(ProviderVersion::new(declared_semantics)?)
            .build())
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    #[test]
    fn arbitrary_numeric_configuration_preserves_exact_values_and_nested_order() {
        let compiled = |configuration: &serde_json::Value| {
            ProviderDescriptor::compiled(
                "test::configured-provider",
                "1.0.0",
                ArtifactIdentity::new("trusted-complete-test-build").unwrap(),
                configuration,
            )
            .unwrap()
            .configuration
        };
        let mut identities = Vec::new();
        for value in [
            0,
            1,
            9_007_199_254_740_991,
            9_007_199_254_740_992,
            9_007_199_254_740_993,
            18_014_398_509_481_984,
            18_014_398_509_481_985,
            u64::MAX - 1,
            u64::MAX,
        ] {
            let numeric =
                compiled(&serde_json::json!({"nested": [{"value": value, "other": true}]}));
            assert!(!identities.contains(&numeric), "{value}");
            identities.push(numeric);
            assert_ne!(
                numeric,
                compiled(
                    &serde_json::json!({"nested": [{"value": value.to_string(), "other": true}]})
                )
            );
            assert_eq!(
                numeric,
                compiled(&serde_json::json!({"nested": [{"other": true, "value": value}]}))
            );
        }
        let failure = ProviderDescriptor::compiled(
            "test::configured-provider",
            "1.0.0",
            ArtifactIdentity::new("trusted-complete-test-build").unwrap(),
            &f64::NAN,
        )
        .unwrap_err();
        assert!(
            failure
                .source()
                .unwrap()
                .source()
                .unwrap()
                .is::<precision_project_format::IdentityNumberError>()
        );
    }

    #[test]
    fn signed_configuration_extrema_remain_exact() {
        let compiled = |configuration: &i128| {
            ProviderDescriptor::compiled(
                "test::signed-provider",
                "1.0.0",
                ArtifactIdentity::new("trusted-complete-signed-test-build").unwrap(),
                configuration,
            )
            .unwrap()
            .configuration
        };
        let values = [
            i128::MIN,
            i128::MIN + 1,
            i128::from(i64::MIN),
            i128::from(i64::MIN) + 1,
            -9_007_199_254_740_993,
            -9_007_199_254_740_992,
            i128::from(i64::MAX) - 1,
            i128::from(i64::MAX),
            i128::MAX - 1,
            i128::MAX,
        ];
        let mut identities = Vec::new();
        for value in values {
            let identity = compiled(&value);
            assert!(!identities.contains(&identity), "{value}");
            identities.push(identity);
        }
    }

    #[test]
    fn descriptor_round_trip_preserves_every_attested_component()
    -> Result<(), Box<dyn std::error::Error>> {
        let descriptor = ProviderDescriptor::compiled(
            "example::decoder",
            "1.0.0",
            ArtifactIdentity::new("trusted-complete-build-a")?,
            &(),
        )?;
        let bytes = serde_json::to_vec(&descriptor)?;
        assert_eq!(
            serde_json::from_slice::<ProviderDescriptor>(&bytes)?,
            descriptor
        );
        let changed = ProviderDescriptor::compiled(
            "example::decoder",
            "1.0.0",
            ArtifactIdentity::new("trusted-complete-build-b")?,
            &(),
        )?;
        assert_ne!(descriptor, changed);
        Ok(())
    }

    #[test]
    fn declared_semantics_round_trip_and_stay_separate_from_the_realisation()
    -> Result<(), Box<dyn std::error::Error>> {
        let declared = ProviderDescriptor::compiled_with_semantics(
            "example::decoder",
            "1.0.0",
            "0.0.24",
            ArtifactIdentity::new("trusted-complete-build-a")?,
            &(),
        )?;
        assert_eq!(
            declared
                .declared_semantics
                .as_ref()
                .map(ProviderVersion::as_str),
            Some("0.0.24")
        );
        let bytes = serde_json::to_vec(&declared)?;
        assert_eq!(
            serde_json::from_slice::<ProviderDescriptor>(&bytes)?,
            declared
        );
        let rebuilt = ProviderDescriptor::compiled_with_semantics(
            "example::decoder",
            "1.0.1",
            "0.0.24",
            ArtifactIdentity::new("trusted-complete-build-b")?,
            &(),
        )?;
        assert_eq!(rebuilt.declared_semantics, declared.declared_semantics);
        assert_ne!(rebuilt.version, declared.version);
        assert_ne!(rebuilt.artifact, declared.artifact);
        Ok(())
    }

    #[test]
    fn a_provider_declaring_no_semantics_has_none() -> Result<(), Box<dyn std::error::Error>> {
        let undeclared = ProviderDescriptor::compiled(
            "example::decoder",
            "1.0.0",
            ArtifactIdentity::new("trusted-complete-build-a")?,
            &(),
        )?;
        assert_eq!(undeclared.declared_semantics, None);
        Ok(())
    }
}
