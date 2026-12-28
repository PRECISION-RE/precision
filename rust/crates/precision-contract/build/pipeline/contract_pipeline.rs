use std::fs;
use std::path::{Path, PathBuf};

use buffa::Message;
use buffa_codegen::generated::compiler::CodeGeneratorRequest;
use buffa_codegen::generated::descriptor::FileDescriptorSet;
use precision_contract_projection::{DescriptorModel, GuardrailChecker, SourceInfo, SourceSet};
use protoc_gen_protovalidate_buffa::emit::Options as ValidatorOptions;
use protoc_gen_protovalidate_buffa::{emit, scan};

use super::error::PipelineError;
use super::output_names::{
    DESCRIPTOR_SET_FILE, VALIDATORS_DIRECTORY, VALIDATORS_INCLUDE_FILE, WIRE_DIRECTORY,
    WIRE_INCLUDE_FILE,
};
use super::validator_modules::validator_modules;

/// The build of a contract: from its `.proto` sources to the wire types, the service traits, the validators and the
/// embedded descriptor set, all in pure Rust.
///
/// The build refuses a contract that breaks a guardrail, before it generates anything.
#[derive(Debug)]
pub(crate) struct ContractPipeline {
    sources: SourceSet,
    entry_files: Vec<String>,
    output: PathBuf,
}

#[bon::bon]
impl ContractPipeline {
    /// The pipeline that compiles `entry_files` of `sources` and writes under `output`.
    #[builder]
    pub(crate) fn new(sources: SourceSet, entry_files: Vec<String>, output: &Path) -> Self {
        Self {
            sources,
            entry_files,
            output: output.to_path_buf(),
        }
    }

    /// Runs the pipeline.
    pub(crate) fn run(&self) -> Result<(), PipelineError> {
        let entry_files: Vec<&str> = self.entry_files.iter().map(String::as_str).collect();
        let compiled = self.sources.compile(&entry_files, SourceInfo::Keep)?;

        let report = GuardrailChecker::check(&DescriptorModel::from_bytes(compiled.bytes())?)?;
        if !report.is_clean() {
            return Err(PipelineError::Guardrails(report));
        }

        fs::create_dir_all(&self.output).map_err(|source| write_error(&self.output, source))?;
        let descriptor_path = self.output.join(DESCRIPTOR_SET_FILE);
        fs::write(&descriptor_path, compiled.bytes())
            .map_err(|source| write_error(&descriptor_path, source))?;

        generate_wire(&descriptor_path, &self.entry_files, &self.output)?;
        generate_validators(compiled.bytes(), &self.entry_files, &self.output)
    }
}

/// Generates the wire types and the service traits with connectrpc-build from the compiled set.
fn generate_wire(
    descriptor_path: &Path,
    entry_files: &[String],
    output: &Path,
) -> Result<(), PipelineError> {
    connectrpc_build::Config::new()
        .descriptor_set(descriptor_path)
        .files(entry_files)
        .out_dir(output.join(WIRE_DIRECTORY))
        .include_file(WIRE_INCLUDE_FILE)
        .emit_rerun_directives(false)
        .compile()
        .map_err(|error| PipelineError::Wire(format!("{error:#}")))
}

/// Generates the validators of the `buf.validate` rules with the library entry points of the generator.
fn generate_validators(
    descriptor_bytes: &[u8],
    entry_files: &[String],
    output: &Path,
) -> Result<(), PipelineError> {
    let set = FileDescriptorSet::decode_from_slice(descriptor_bytes)?;
    let request = CodeGeneratorRequest {
        file_to_generate: entry_files.to_vec(),
        proto_file: set.file,
        ..Default::default()
    };
    let validators =
        scan::gather(&request).map_err(|error| PipelineError::Validators(format!("{error:#}")))?;
    let options = ValidatorOptions {
        packaging: false,
        file_per_package: true,
        ..Default::default()
    };
    let files = emit::render_with_options(&validators, &options)
        .map_err(|error| PipelineError::Validators(format!("{error:#}")))?;

    let directory = output.join(VALIDATORS_DIRECTORY);
    fs::create_dir_all(&directory).map_err(|source| write_error(&directory, source))?;
    let mut names = Vec::new();
    for file in files {
        let name = file.name.unwrap_or_default();
        let path = directory.join(&name);
        fs::write(&path, file.content.unwrap_or_default())
            .map_err(|source| write_error(&path, source))?;
        names.push(name);
    }
    let include_path = output.join(VALIDATORS_INCLUDE_FILE);
    fs::write(&include_path, validator_modules(&names))
        .map_err(|source| write_error(&include_path, source))
}

fn write_error(path: &Path, source: std::io::Error) -> PipelineError {
    PipelineError::Write {
        path: path.to_path_buf(),
        source,
    }
}
