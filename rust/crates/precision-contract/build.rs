//! Builds the contract: compiles the proto files in pure Rust, refuses a contract that breaks a guardrail, generates
//! the wire types, the service traits and the validators, and writes the descriptor set the crate embeds.
//!
//! The same pipeline builds the fixtures the tests of the crate use to compare the validators with the JSON Schema.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use precision_contract_projection::{SourceSet, proto_files};

#[path = "build/constants.rs"]
mod constants;
#[path = "build/pipeline/mod.rs"]
mod pipeline;

use constants::{CONTRACT_ROOT, FIXTURE_OUTPUT, FIXTURE_ROOT, GENERATED_PACKAGES};
use pipeline::{ContractPipeline, PipelineError};

fn main() -> ExitCode {
    match build() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report_failure(&error);
            ExitCode::FAILURE
        }
    }
}

fn build() -> Result<(), PipelineError> {
    let manifest = PathBuf::from(required_variable("CARGO_MANIFEST_DIR"));
    let output = PathBuf::from(required_variable("OUT_DIR"));
    let contract_root = manifest.join(CONTRACT_ROOT);
    let fixture_root = manifest.join(FIXTURE_ROOT);

    rerun_if_changed(&contract_root);
    rerun_if_changed(&fixture_root);

    let contract_files = proto_files(&contract_root, &contract_root.join(GENERATED_PACKAGES))?;
    ContractPipeline::builder()
        .sources(SourceSet::new().with_directory(&contract_root))
        .entry_files(contract_files)
        .output(&output)
        .build()
        .run()?;

    let fixture_files = proto_files(&fixture_root, &fixture_root.join(GENERATED_PACKAGES))?;
    ContractPipeline::builder()
        .sources(
            SourceSet::new()
                .with_directory(&fixture_root)
                .with_directory(&contract_root),
        )
        .entry_files(fixture_files)
        .output(&output.join(FIXTURE_OUTPUT))
        .build()
        .run()
}

fn required_variable(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn rerun_if_changed(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
}

#[expect(
    clippy::print_stderr,
    reason = "a build script reports why it failed on its standard error"
)]
fn report_failure(error: &PipelineError) {
    eprintln!("the contract does not build: {error}");
}
