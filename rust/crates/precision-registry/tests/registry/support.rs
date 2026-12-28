//! Fixture contracts the tests compile.

use std::path::{Path, PathBuf};

use precision_contract_projection::{SourceInfo, SourceSet};

/// Name of the virtual file that holds a fixture.
const FIXTURE_FILE: &str = "fixture/v1/fixture.proto";

/// Directory of the contract sources of the repository.
fn contract_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../proto")
}

/// The descriptor set of the fixture `body`, compiled after a header that imports the registry options.
pub(crate) fn fixture_descriptor_set(body: &str) -> Vec<u8> {
    let source = format!(
        "syntax = \"proto3\";\npackage fixture.v1;\nimport \"buf/validate/validate.proto\";\nimport \"precision/registry/v1/registry.proto\";\n{body}"
    );
    SourceSet::new()
        .with_directory(contract_root())
        .with_virtual_file(FIXTURE_FILE, &source)
        .compile(&[FIXTURE_FILE], SourceInfo::Keep)
        .unwrap()
        .into_bytes()
}
