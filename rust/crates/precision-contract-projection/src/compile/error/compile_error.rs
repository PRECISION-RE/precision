use std::path::PathBuf;

use thiserror::Error;

/// Why the sources of the contract could not be compiled to a descriptor set.
#[derive(Debug, Error)]
pub enum CompileError {
    /// An entry file is in no source directory and is not a virtual file.
    #[error("the entry file {name} is in no source directory and is no virtual file")]
    EntryFileNotFound {
        /// Name of the entry file, relative to the source directories.
        name: String,
    },
    /// A source directory could not be read.
    #[error("the proto sources under {path} could not be listed: {source}")]
    ListSources {
        /// The directory.
        path: PathBuf,
        /// What the file system reported.
        source: std::io::Error,
    },
    /// The compiler refused the sources.
    #[error("the contract sources do not compile: {0}")]
    Sources(#[from] protox::Error),
    /// The compiled set could not be read back for rewriting.
    #[error("the compiled descriptor set could not be decoded: {0}")]
    Decode(#[from] buffa::DecodeError),
}
