use std::path::PathBuf;

use precision_contract_projection::{CompileError, DescriptorError, GuardrailReport};
use thiserror::Error;

/// Why the contract pipeline stopped.
#[derive(Debug, Error)]
pub(crate) enum PipelineError {
    /// An output file or directory could not be written.
    #[error("{path} could not be written: {source}")]
    Write {
        /// The path.
        path: PathBuf,
        /// What the file system reported.
        source: std::io::Error,
    },
    /// The sources do not compile.
    #[error("{0}")]
    Compile(#[from] CompileError),
    /// The compiled set cannot be read by the descriptor model.
    #[error("{0}")]
    Descriptor(#[from] DescriptorError),
    /// The contract breaks a guardrail, which the build refuses.
    #[error("the contract breaks its guardrails:\n{0}")]
    Guardrails(GuardrailReport),
    /// The compiled set cannot be decoded for the validator generator.
    #[error("the compiled descriptor set cannot be decoded: {0}")]
    Decode(#[from] buffa::DecodeError),
    /// The wire types and service traits could not be generated.
    #[error("the wire types could not be generated: {0}")]
    Wire(String),
    /// The validators could not be generated.
    #[error("the validators could not be generated: {0}")]
    Validators(String),
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use precision_contract_projection::{
        CompileError, DescriptorError, DescriptorModel, SourceInfo, SourceSet,
    };

    use super::PipelineError;

    #[test]
    fn compiler_refusals_are_immediate_pipeline_sources() {
        let compile = SourceSet::new()
            .compile(&["absent.proto"], SourceInfo::Drop)
            .unwrap_err();
        let diagnostic = compile.to_string();
        let pipeline = PipelineError::from(compile);
        assert_eq!(pipeline.to_string(), diagnostic);
        assert!(matches!(
            pipeline.source().unwrap().downcast_ref::<CompileError>().unwrap(),
            CompileError::EntryFileNotFound { name } if name == "absent.proto"
        ));
    }

    #[test]
    fn descriptor_refusals_retain_the_immediate_and_pool_sources() {
        let descriptor = DescriptorModel::from_bytes(&[0xff]).unwrap_err();
        let pipeline = PipelineError::from(descriptor);
        let descriptor = pipeline
            .source()
            .unwrap()
            .downcast_ref::<DescriptorError>()
            .unwrap();
        let DescriptorError::Pool(pool) = descriptor else {
            panic!("invalid descriptor bytes must retain the pool refusal")
        };
        assert!(std::ptr::eq(
            descriptor.source().unwrap().downcast_ref().unwrap(),
            pool
        ));
    }
}
