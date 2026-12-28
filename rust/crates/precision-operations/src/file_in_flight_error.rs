use std::path::PathBuf;

use thiserror::Error;

/// Refusal of the in-flight file of a previous run, naming the file and the field.
#[derive(Debug, Error)]
pub(crate) enum FileInFlightError {
    /// The file is not a list of recorded passes, or holds a count that cannot be read exactly.
    #[error("the in-flight file {path:?} cannot be read at {field}")]
    Unreadable {
        /// The in-flight file.
        path: PathBuf,
        /// Path of the field in the file, as the reader names it.
        field: String,
        /// The reader's refusal of the field.
        #[source]
        source: serde_json::Error,
    },
}
