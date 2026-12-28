//! Generates frozen contract services for incompatible-peer fixtures.

#[cfg(feature = "legacy-contract")]
#[path = "src/legacy_contract/descriptor.rs"]
mod legacy_descriptor;

#[cfg(feature = "legacy-contract")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use buffa_codegen::generated::descriptor::FileDescriptorSet;
    use std::path::PathBuf;

    println!("cargo:rerun-if-changed=src/legacy_contract/precision-contract.binpb");
    let output = PathBuf::from(std::env::var("OUT_DIR")?);
    let descriptor_path = output.join("legacy_contract.binpb");
    std::fs::write(&descriptor_path, legacy_descriptor::DESCRIPTOR_BYTES)?;
    let descriptors = buffa_codegen::tooling_decode_options()?
        .decode_from_slice::<FileDescriptorSet>(legacy_descriptor::DESCRIPTOR_BYTES)?;
    let files: Vec<_> = descriptors
        .file
        .iter()
        .filter_map(|file| file.name.as_deref())
        .filter(|name| name.starts_with("precision/"))
        .collect();
    connectrpc_build::Config::new()
        .descriptor_set(&descriptor_path)
        .files(&files)
        .out_dir(output.join("legacy_contract"))
        .include_file("_connectrpc.rs")
        .emit_rerun_directives(false)
        .compile()?;
    Ok(())
}

#[cfg(not(feature = "legacy-contract"))]
fn main() {}
