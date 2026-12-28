use std::path::PathBuf;

use precision_binary_model::InputIdentityParseError;
use semver::Version;
use thiserror::Error;

/// Failure executing the native oracle or maintaining its committed pairing.
#[derive(Debug, Error)]
pub enum NativeSemanticsError {
    /// The fixture process failed.
    #[error("native semantics fixture execution failed")]
    Oracle(#[from] crate::CargoRunError),
    /// The fixture process omitted its typed receipt.
    #[error("native semantics oracle emitted no receipt")]
    MissingReceipt,
    /// Multiple receipts make the result ambiguous.
    #[error("native semantics oracle emitted multiple receipts")]
    DuplicateReceipt,
    /// The emitted JSON did not satisfy the shared receipt schema.
    #[error("native semantics oracle receipt is invalid")]
    Receipt(#[source] serde_json::Error),
    /// No actual fixture was admitted.
    #[error("native semantics oracle admitted no fixture")]
    EmptyFixtures,
    /// The committed pairing could not be read.
    #[error("could not read native semantics baseline `{path}`")]
    Read {
        /// Pairing file requested by the gate.
        path: PathBuf,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
    /// A required pairing field was absent.
    #[error("native semantics baseline is missing `{field}`")]
    MissingField {
        /// Required field absent from the complete pairing.
        field: &'static str,
    },
    /// A pairing field appeared more than once.
    #[error("native semantics baseline repeats `{field}` on line {line}")]
    DuplicateField {
        /// Repeated pairing field.
        field: &'static str,
        /// One-based duplicate occurrence line.
        line: usize,
    },
    /// A line had no field/value separator.
    #[error("native semantics baseline has no field delimiter on line {line}")]
    MissingDelimiter {
        /// One-based line without a delimiter.
        line: usize,
    },
    /// A field outside the pairing schema appeared.
    #[error("native semantics baseline has unknown field `{field}` on line {line}")]
    UnknownField {
        /// Unrecognized field name.
        field: String,
        /// One-based unknown field line.
        line: usize,
    },
    /// The pairing version was malformed.
    #[error("native semantics baseline version is invalid")]
    Version(#[source] semver::Error),
    /// The pairing digest was malformed.
    #[error("native semantics baseline digest is invalid")]
    Digest(#[source] InputIdentityParseError),
    /// Re-derivation cannot bless output without a forward version assignment.
    #[error("native semantics re-derivation requires a version above {baseline}, actual {actual}")]
    VersionNotAdvanced {
        /// Already committed pairing version.
        baseline: Version,
        /// Version executed by the actual oracle.
        actual: Version,
    },
    /// The explicit pairing write failed.
    #[error("could not write native semantics baseline `{path}`")]
    Write {
        /// Pairing file being written explicitly.
        path: PathBuf,
        /// Underlying filesystem failure.
        #[source]
        source: std::io::Error,
    },
}
