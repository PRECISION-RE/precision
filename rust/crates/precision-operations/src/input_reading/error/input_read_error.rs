use std::collections::TryReserveError;
use std::io;
use std::path::PathBuf;

use thiserror::Error;

/// Failure while reading admitted original input bytes.
#[derive(Debug, Error)]
pub enum InputReadError {
    /// The filesystem refused the input read.
    #[error("the input file {} cannot be read", path.display())]
    Read {
        /// Original input location.
        path: PathBuf,
        /// Filesystem failure.
        #[source]
        source: io::Error,
    },
    /// The allocator refused an already admitted input buffer.
    #[error("an admitted input allocation failed: {0}")]
    Allocation(#[from] TryReserveError),
    /// A reader violated its supplied buffer length.
    #[error("the input reader returned {returned} bytes for a {capacity}-byte buffer")]
    InvalidReadLength {
        /// Length reported by the reader.
        returned: usize,
        /// Length of the supplied buffer.
        capacity: usize,
    },
}
