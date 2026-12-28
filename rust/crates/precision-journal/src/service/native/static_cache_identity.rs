use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{Producer, ProducerName, ProducerVersion};
use precision_reproducibility::{ArtifactIdentity, ProviderDescriptor};
use precision_resource_bounds::IdentityBounds;
use serde::Serialize;

use super::{NativeIdentityError, constants};
#[cfg(test)]
use crate::{ArbitrationSnapshot, CacheKey};
use crate::{CacheConfiguration, CacheIdentity};

#[derive(Debug, Serialize, bon::Builder)]
pub(super) struct StaticCacheIdentity<'a> {
    pub identity_schema: u32,
    pub native_report_schema: u32,
    pub load_origin: &'a ProviderDescriptor,
    pub primary_decoder: &'a ProviderDescriptor,
    pub metadata: Option<&'a ProviderDescriptor>,
    pub native_artifact: &'a ArtifactIdentity,
    pub additional_entries: &'a [VirtualAddress],
    pub minimum_string_characters: u32,
    pub bounds: &'a IdentityBounds,
}

impl StaticCacheIdentity<'_> {
    /// Cache key of the report of `input`, whose analysis consumed the snapshot-derived inputs `witness` names.
    #[cfg(test)]
    fn key(
        &self,
        input: InputIdentity,
        snapshot: &ArbitrationSnapshot,
        witness: InputIdentity,
    ) -> Result<CacheKey, NativeIdentityError> {
        Ok(snapshot.cache_key(self.identity(input)?, witness))
    }

    pub(super) fn identity(
        &self,
        input: InputIdentity,
    ) -> Result<CacheIdentity, NativeIdentityError> {
        let encoded = precision_project_format::encode_identity(self)
            .map_err(NativeIdentityError::Encoding)?;
        let identity = CacheIdentity::builder()
            .input(input)
            .producer(
                Producer::builder()
                    .name(ProducerName::new(
                        precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME,
                    )?)
                    .version(ProducerVersion::new(
                        precision_static_analysis::ANALYZER_VERSION,
                    )?)
                    .build(),
            )
            .configuration(CacheConfiguration::of(&encoded))
            .build();
        Ok(identity)
    }

    pub(super) const fn schemas() -> (u32, u32) {
        (constants::IDENTITY_SCHEMA, constants::NATIVE_REPORT_SCHEMA)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate as precision_journal;
    use precision_reproducibility::{
        FrozenInputIdentity, ProviderConfiguration, ProviderName, ProviderVersion,
    };
    use precision_resource_bounds::{
        BoundDeclarations, BoundRole, IntoEnumIterator as _, ResourceBound, ResourceBounds,
        ResourceRunOwner,
    };

    #[test]
    fn each_declared_per_item_limit_preserves_full_range_integer_key_identity() {
        let artifact = ArtifactIdentity::new("trusted-complete-key-test-build").unwrap();
        let provider =
            ProviderDescriptor::compiled("test::provider", "1.0.0", artifact.clone(), &()).unwrap();
        let snapshot = super::super::test_snapshot::snapshot_for_generation(
            precision_journal::Sequence::new(7),
        );
        let default_bounds = IdentityBounds::default();
        let (identity_schema, native_report_schema) = StaticCacheIdentity::schemas();
        let default_identity = StaticCacheIdentity::builder()
            .identity_schema(identity_schema)
            .native_report_schema(native_report_schema)
            .load_origin(&provider)
            .primary_decoder(&provider)
            .native_artifact(&artifact)
            .additional_entries(&[])
            .minimum_string_characters(4)
            .bounds(&default_bounds)
            .build();
        assert_eq!(
            precision_project_format::encode_identity(&default_identity).unwrap(),
            precision_project_format::encode_record(&default_identity).unwrap()
        );
        for bound in ResourceBound::iter() {
            let mut keys = Vec::new();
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
                let mut configured = ResourceBounds::default();
                configured.set_limit(bound, value);
                let mut declarations = BoundDeclarations::default();
                declarations.declare(bound, BoundRole::Identity);
                let owner = ResourceRunOwner::builder()
                    .bounds(&configured)
                    .declarations(&declarations)
                    .build();
                let bounds = owner.resources().identity_bounds();
                assert_eq!(bounds.iter().count(), 1);
                let (declared, limit) = bounds.iter().next().unwrap();
                assert_eq!(declared, bound);
                assert_eq!(limit.value(), value);
                assert_eq!(owner.attestation().unwrap().iter().count(), 0);
                let (identity_schema, native_report_schema) = StaticCacheIdentity::schemas();
                let key = StaticCacheIdentity::builder()
                    .identity_schema(identity_schema)
                    .native_report_schema(native_report_schema)
                    .load_origin(&provider)
                    .primary_decoder(&provider)
                    .native_artifact(&artifact)
                    .additional_entries(&[])
                    .minimum_string_characters(4)
                    .bounds(&bounds)
                    .build()
                    .key(
                        InputIdentity::of_content(b"actual-input"),
                        &snapshot,
                        InputIdentity::of_content(b"no-return-witness"),
                    )
                    .unwrap();
                assert!(!keys.contains(&key), "{bound:?}={value}");
                keys.push(key);
            }
        }
    }

    #[test]
    fn whole_run_and_unused_limits_never_name_the_cache_configuration() {
        let artifact = ArtifactIdentity::new("trusted-complete-key-test-build").unwrap();
        let provider =
            ProviderDescriptor::compiled("test::provider", "1.0.0", artifact.clone(), &()).unwrap();
        let snapshot = super::super::test_snapshot::snapshot_for_generation(
            precision_journal::Sequence::new(7),
        );
        let (identity_schema, native_report_schema) = StaticCacheIdentity::schemas();
        let key = |bounds: &IdentityBounds| {
            StaticCacheIdentity::builder()
                .identity_schema(identity_schema)
                .native_report_schema(native_report_schema)
                .load_origin(&provider)
                .primary_decoder(&provider)
                .native_artifact(&artifact)
                .additional_entries(&[])
                .minimum_string_characters(4)
                .bounds(bounds)
                .build()
                .key(
                    InputIdentity::of_content(b"actual-input"),
                    &snapshot,
                    InputIdentity::of_content(b"no-return-witness"),
                )
                .unwrap()
        };
        let baseline = key(&IdentityBounds::default());
        for bound in ResourceBound::iter() {
            for value in [0, 1, u64::MAX] {
                let mut configured = ResourceBounds::default();
                configured.set_limit(bound, value);
                for consumed in [false, true] {
                    let mut declarations = BoundDeclarations::default();
                    if consumed {
                        declarations.declare(bound, BoundRole::Attestation);
                    }
                    let owner = ResourceRunOwner::builder()
                        .bounds(&configured)
                        .declarations(&declarations)
                        .build();
                    let resources = owner.resources();
                    if consumed {
                        resources.check(bound, 0).unwrap();
                    }
                    assert_eq!(key(&resources.identity_bounds()), baseline);
                    let attestation = owner.attestation().unwrap();
                    if consumed {
                        let recorded: Vec<_> = attestation
                            .iter()
                            .map(|(recorded, limit)| (recorded, limit.value()))
                            .collect();
                        assert_eq!(recorded, [(bound, value)]);
                    } else {
                        assert_eq!(attestation.iter().count(), 0);
                    }
                }
            }
        }
    }

    #[test]
    fn every_provider_attestation_component_changes_the_canonical_namespace() {
        let artifact = ArtifactIdentity::new("trusted-complete-test-composition-a").unwrap();
        let provider =
            ProviderDescriptor::compiled("test::provider", "1.0.0", artifact.clone(), &()).unwrap();
        let bounds = IdentityBounds::default();
        let snapshot = super::super::test_snapshot::snapshot_for_generation(
            precision_journal::Sequence::new(7),
        );
        let key =
            |descriptor: &ProviderDescriptor, identity_schema, native_report_schema, input| {
                StaticCacheIdentity::builder()
                    .identity_schema(identity_schema)
                    .native_report_schema(native_report_schema)
                    .load_origin(&provider)
                    .primary_decoder(descriptor)
                    .native_artifact(&artifact)
                    .additional_entries(&[])
                    .minimum_string_characters(4)
                    .bounds(&bounds)
                    .build()
                    .key(
                        input,
                        &snapshot,
                        InputIdentity::of_content(b"no-return-witness"),
                    )
                    .unwrap()
            };
        let input = InputIdentity::of_content(b"actual-input-a");
        let (identity_schema, native_report_schema) = StaticCacheIdentity::schemas();
        let baseline = key(&provider, identity_schema, native_report_schema, input);
        assert_eq!(
            baseline.identity().producer().name().as_str(),
            precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME
        );
        assert_eq!(
            baseline.identity().producer().version().as_str(),
            precision_static_analysis::ANALYZER_VERSION
        );
        let mut changed_name = provider.clone();
        changed_name.name = ProviderName::new("test::another-provider").unwrap();
        let mut changed_version = provider.clone();
        changed_version.version = ProviderVersion::new("1.0.1").unwrap();
        let mut changed_artifact = provider.clone();
        changed_artifact.artifact =
            ArtifactIdentity::new("trusted-complete-test-composition-b").unwrap();
        let mut changed_configuration = provider.clone();
        changed_configuration.configuration =
            ProviderConfiguration::of_configuration(b"different-actual-settings");
        let mut changed_external = provider.clone();
        changed_external
            .frozen_inputs
            .push(FrozenInputIdentity::of_content(
                b"captured-external-content",
            ));
        for descriptor in [
            changed_name,
            changed_version,
            changed_artifact,
            changed_configuration,
            changed_external,
        ] {
            assert_ne!(
                key(&descriptor, identity_schema, native_report_schema, input),
                baseline
            );
        }
        assert_ne!(
            key(&provider, identity_schema + 1, native_report_schema, input),
            baseline
        );
        assert_ne!(
            key(&provider, identity_schema, native_report_schema + 1, input),
            baseline
        );
        assert_ne!(
            key(
                &provider,
                identity_schema,
                native_report_schema,
                InputIdentity::of_content(b"actual-input-b")
            ),
            baseline
        );
        let changed_generation = super::super::test_snapshot::snapshot_for_generation(
            precision_journal::Sequence::new(8),
        );
        let witness = InputIdentity::of_content(b"no-return-witness");
        assert_eq!(
            baseline,
            changed_generation.cache_key(baseline.identity().clone(), witness)
        );
        assert_ne!(
            baseline,
            changed_generation.cache_key(
                baseline.identity().clone(),
                InputIdentity::of_content(b"other-no-return-witness"),
            )
        );
    }
}
