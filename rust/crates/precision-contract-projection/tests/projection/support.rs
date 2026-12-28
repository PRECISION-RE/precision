//! Contract sources and compiled fixtures the tests share.

use std::path::{Path, PathBuf};

use precision_contract_projection::{DescriptorModel, SourceInfo, SourceSet};
use precision_fixtures::RegistrySource;

/// File that declares the registry options.
pub(crate) const REGISTRY_FILE: &str = "precision/registry/v1/registry.proto";

/// Name of the virtual file that holds a fixture.
pub(crate) const FIXTURE_FILE: &str = "fixture/v1/fixture.proto";

/// Directory of the contract sources of the repository.
pub(crate) fn contract_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../proto")
}

/// The contract sources of the repository.
pub(crate) fn contract_sources() -> SourceSet {
    SourceSet::new().with_directory(contract_root())
}

/// The registry options source of the repository.
pub(crate) fn registry_source() -> RegistrySource {
    RegistrySource::new(std::fs::read_to_string(contract_root().join(REGISTRY_FILE)).unwrap())
}

/// The registry and validation sources of the repository with the fixture `source` as `FIXTURE_FILE`.
pub(crate) fn fixture_sources(source: &str) -> SourceSet {
    contract_sources().with_virtual_file(FIXTURE_FILE, source)
}

/// The model of the fixture `source`, compiled with its comments.
pub(crate) fn fixture_model(source: &str) -> DescriptorModel {
    let compiled = fixture_sources(source)
        .compile(&[FIXTURE_FILE], SourceInfo::Keep)
        .unwrap();
    DescriptorModel::from_bytes(compiled.bytes()).unwrap()
}

/// A fixture file of the package `fixture.v1` that imports the registry options and the validation rules, holding
/// `body` after its header.
pub(crate) fn fixture_with_header(body: &str) -> String {
    fixture_in_package("fixture.v1", body)
}

/// A fixture file of the package `package` that imports the registry options and the validation rules, holding
/// `body` after its header.
pub(crate) fn fixture_in_package(package: &str, body: &str) -> String {
    format!(
        "syntax = \"proto3\";\npackage {package};\nimport \"buf/validate/validate.proto\";\nimport \"precision/registry/v1/registry.proto\";\n{body}"
    )
}
