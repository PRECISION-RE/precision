use thiserror::Error;

/// Rejection of a format version.
#[derive(Debug, Error)]
pub enum FormatError {
    /// The text is not a version number.
    #[error("{text:?} is not a format version")]
    Malformed {
        /// The text read.
        text: String,
        /// Why it does not parse.
        #[source]
        source: semver::Error,
    },
    /// The project was written by a newer release than this one.
    #[error("the project format {found} is newer than the supported format {supported}")]
    Newer {
        /// Version the project declares.
        found: String,
        /// Version this release writes and reads.
        supported: String,
    },
    /// The project was written by an older release and no upgrade step exists.
    #[error(
        "the project format {found} is older than the supported format {supported} and no upgrade step is available"
    )]
    UpgradeUnavailable {
        /// Version the project declares.
        found: String,
        /// Version this release writes and reads.
        supported: String,
    },
}
