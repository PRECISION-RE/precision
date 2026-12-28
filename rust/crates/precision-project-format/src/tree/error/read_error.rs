use std::io;

use precision_resource_bounds::ResourceBoundError;
use thiserror::Error;

/// Failure to read a file of the tree.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The file is larger than the bound on the size of a project file.
    #[error("the file exceeds a resource bound")]
    Bound(#[from] ResourceBoundError),
    /// The operating system refused to read the file.
    #[error("the file cannot be read")]
    Io(#[from] io::Error),
}
