use std::fs;
use std::io;

use precision_contract_projection::{
    CompatibilityDiff, CompiledContract, DescriptorModel, GuardrailChecker, SourceInfo, SourceSet,
    proto_files,
};

use super::baseline_written::BaselineWritten;
use super::compatibility_verdict::CompatibilityVerdict;
use super::constants::{PACKAGES_DIRECTORY_NAME, UNDECLARED_VERSION};
use super::error::ContractError;
use crate::workspace::WorkspaceFiles;

/// Gate over the contract sources and the baseline of the last released contract.
#[derive(Debug)]
pub struct ContractCompatibilityGate<'a> {
    files: &'a WorkspaceFiles,
}

impl<'a> ContractCompatibilityGate<'a> {
    /// Gate of the workspace described by `files`.
    #[must_use]
    pub const fn new(files: &'a WorkspaceFiles) -> Self {
        Self { files }
    }

    /// Compares the contract sources with the baseline.
    ///
    /// The sources must compile. When no baseline exists the run passes without comparing, unless
    /// `require_baseline` is set.
    ///
    /// # Errors
    ///
    /// [`ContractError`] when the sources do not compile, or the baseline cannot be read or decoded.
    pub fn check(&self, require_baseline: bool) -> Result<CompatibilityVerdict, ContractError> {
        let current = self.compile()?;
        let path = self.files.contract_baseline();
        let baseline_bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(CompatibilityVerdict::NoBaseline {
                    path,
                    required: require_baseline,
                });
            }
            Err(source) => return Err(ContractError::ReadBaseline { path, source }),
        };
        let report = CompatibilityDiff::between(
            &DescriptorModel::from_bytes(&baseline_bytes)?,
            &DescriptorModel::from_bytes(current.bytes())?,
        )?;
        Ok(CompatibilityVerdict::Compared { report })
    }

    /// Every text of an answer declared the product's that no pattern or closed list fixes, from the sources.
    ///
    /// # Errors
    ///
    /// [`ContractError`] when the sources do not compile or their descriptor set cannot be read.
    pub fn open_product_texts(&self) -> Result<Vec<String>, ContractError> {
        let model = DescriptorModel::from_bytes(self.compile()?.bytes())?;
        Ok(GuardrailChecker::open_product_texts(&model)?)
    }

    /// Writes the descriptor set of the contract sources as the baseline.
    ///
    /// The contract must satisfy its guardrails. An existing baseline is replaced only when the contract is
    /// compatible with it, unless `allow_incompatible` is set, which a release that breaks its clients declares.
    ///
    /// # Errors
    ///
    /// [`ContractError::Guardrails`] when the contract breaks a guardrail;
    /// [`ContractError::IncompatibleWithBaseline`] when it breaks the existing baseline and the break was not
    /// allowed; other [`ContractError`] values when a file cannot be read or written.
    pub fn write_baseline(
        &self,
        allow_incompatible: bool,
    ) -> Result<BaselineWritten, ContractError> {
        let compiled = self.compile()?;
        let model = DescriptorModel::from_bytes(compiled.bytes())?;
        let guardrails = GuardrailChecker::check(&model)?;
        if !guardrails.is_clean() {
            return Err(ContractError::Guardrails(guardrails));
        }
        if !allow_incompatible
            && let CompatibilityVerdict::Compared { report } = self.check(false)?
            && !report.is_compatible()
        {
            return Err(ContractError::IncompatibleWithBaseline(report));
        }
        let bytes = compiled.without_source_info()?.into_bytes();
        let path = self.files.contract_baseline();
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory).map_err(|source| ContractError::WriteBaseline {
                path: directory.to_path_buf(),
                source,
            })?;
        }
        fs::write(&path, &bytes).map_err(|source| ContractError::WriteBaseline {
            path: path.clone(),
            source,
        })?;
        let version = model.contract_version()?.map_or_else(
            || UNDECLARED_VERSION.to_owned(),
            |version| version.to_string(),
        );
        Ok(BaselineWritten::new(path, version, bytes.len()))
    }

    /// The contract sources compiled with every file under the packages directory as an entry file.
    fn compile(&self) -> Result<CompiledContract, ContractError> {
        let root = self.files.contract_directory();
        let entries = proto_files(&root, &root.join(PACKAGES_DIRECTORY_NAME))?;
        let entry_names: Vec<&str> = entries.iter().map(String::as_str).collect();
        Ok(SourceSet::new()
            .with_directory(&root)
            .compile(&entry_names, SourceInfo::Drop)?)
    }
}
