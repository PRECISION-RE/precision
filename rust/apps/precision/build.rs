//! Compiled production provenance for the executing application.

#![forbid(unsafe_code)]

#[path = "build/metadata.rs"]
mod metadata;

fn main() -> Result<(), metadata::BuildMetadataError> {
    metadata::emit()
}
