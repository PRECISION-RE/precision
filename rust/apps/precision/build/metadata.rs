use precision_build_provenance::BuildIdentity;
use precision_build_provenance::constants::{BUILD_INSTANCE_INPUT, COMPILED_BUILD_IDENTITY};
use precision_project_format::encode_record;
use std::io::Write;

#[path = "error/build_metadata_error.rs"]
mod error;
pub(super) use error::BuildMetadataError;

pub(super) fn emit() -> Result<(), BuildMetadataError> {
    let mut output = std::io::stdout().lock();
    writeln!(output, "cargo::rerun-if-env-changed={BUILD_INSTANCE_INPUT}")?;
    let marker = std::env::var_os(BUILD_INSTANCE_INPUT).unwrap_or_default();
    let target = std::env::var("TARGET")?;
    let identity = BuildIdentity::from_compiled(&marker.to_string_lossy(), &target)?;
    let encoded = encode_record(&identity)?;
    let encoded = std::str::from_utf8(&encoded)?;
    writeln!(
        output,
        "cargo::rustc-env={COMPILED_BUILD_IDENTITY}={encoded}"
    )?;
    Ok(())
}
