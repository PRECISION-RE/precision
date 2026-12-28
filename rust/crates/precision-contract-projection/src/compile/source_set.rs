use std::path::PathBuf;

use protox::Compiler;
use protox::file::{ChainFileResolver, GoogleFileResolver, IncludeFileResolver};

use super::compiled_contract::CompiledContract;
use super::error::CompileError;
use super::source_info::SourceInfo;
use super::virtual_files::VirtualFiles;

/// The protobuf sources of a contract: source directories and files held in memory.
///
/// Virtual files are searched before the directories, the directories in the order they were added, and the
/// well-known protobuf files last.
#[derive(Debug, Clone, Default)]
pub struct SourceSet {
    directories: Vec<PathBuf>,
    virtual_files: VirtualFiles,
}

impl SourceSet {
    /// A set with no source.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// This set with the directory `directory` added to the places imports are searched.
    #[must_use]
    pub fn with_directory(mut self, directory: impl Into<PathBuf>) -> Self {
        self.directories.push(directory.into());
        self
    }

    /// This set with the file `name` holding `source`, as a file of the sources would.
    #[must_use]
    pub fn with_virtual_file(mut self, name: &str, source: &str) -> Self {
        self.virtual_files.insert(name, source);
        self
    }

    /// Compiles `entry_files`, named relative to the source directories, with everything they import.
    ///
    /// # Errors
    ///
    /// [`CompileError::EntryFileNotFound`] for an entry file no source holds, [`CompileError::Sources`] when the
    /// sources do not compile.
    pub fn compile(
        &self,
        entry_files: &[&str],
        source_info: SourceInfo,
    ) -> Result<CompiledContract, CompileError> {
        let mut resolver = ChainFileResolver::new();
        resolver.add(self.virtual_files.clone());
        for directory in &self.directories {
            resolver.add(IncludeFileResolver::new(directory.clone()));
        }
        resolver.add(GoogleFileResolver::new());

        let mut compiler = Compiler::with_file_resolver(resolver);
        compiler
            .include_imports(true)
            .include_source_info(source_info == SourceInfo::Keep);
        for name in entry_files {
            let path = self.entry_path(name)?;
            compiler.open_file(path)?;
        }
        Ok(CompiledContract::new(compiler.encode_file_descriptor_set()))
    }

    /// The path the compiler opens for the entry file `name`.
    fn entry_path(&self, name: &str) -> Result<PathBuf, CompileError> {
        if self.virtual_files.contains(name) {
            return Ok(PathBuf::from(name));
        }
        self.directories
            .iter()
            .map(|directory| directory.join(name))
            .find(|path| path.is_file())
            .ok_or_else(|| CompileError::EntryFileNotFound {
                name: name.to_owned(),
            })
    }
}
