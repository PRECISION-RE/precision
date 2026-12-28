//! The descriptor models the tests read.

use std::path::{Path, PathBuf};

use precision_contract_projection::DescriptorModel;
use precision_fixtures::RegistrySource;

/// The descriptor set of the fixtures, built beside the contract.
const FIXTURE_DESCRIPTOR_SET: &[u8] = include_bytes!(concat!(
    env!("OUT_DIR"),
    "/fixtures/contract_descriptor.bin"
));

/// The contract as the crate embeds it.
pub(crate) fn contract_model() -> DescriptorModel {
    DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET).unwrap()
}

/// The fixtures that carry one validation rule on each field.
pub(crate) fn fixture_model() -> DescriptorModel {
    DescriptorModel::from_bytes(FIXTURE_DESCRIPTOR_SET).unwrap()
}

/// The version text the registry options source declares, whatever the release assigned.
pub(crate) fn declared_version() -> String {
    RegistrySource::new(
        std::fs::read_to_string(contract_root().join("precision/registry/v1/registry.proto"))
            .unwrap(),
    )
    .declared_version()
    .unwrap()
    .to_owned()
}

/// Directory of the contract sources of the repository.
pub(crate) fn contract_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../proto")
}
