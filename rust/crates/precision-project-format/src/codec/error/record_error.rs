use thiserror::Error;

/// Rejection of a record that is not canonical JSON of the expected shape.
#[derive(Debug, Error)]
pub enum RecordError {
    /// The typed record cannot be captured in the Serde data model.
    #[error("the typed record cannot be captured")]
    Capture(#[source] serde_content::Error),
    /// The identity contains an unsupported numeric value.
    #[error("the identity contains an unsupported numeric value")]
    IdentityNumber(#[from] super::IdentityNumberError),
    /// The canonical name of a map key cannot be read back.
    #[error("the canonical name of a map key cannot be read back")]
    MemberNameDecode(#[source] serde_json::Error),
    /// The canonical name probe of a map key contains no name.
    #[error("the canonical name probe of a map key contains no name")]
    MemberNameMissing,
    /// The record cannot be written as canonical JSON.
    #[error("the record cannot be written as canonical JSON")]
    Encode(#[source] serde_json::Error),
    /// The bytes are not a JSON record of the expected shape.
    #[error("the bytes are not a record of the expected shape")]
    Malformed(#[source] serde_json::Error),
    /// The record serialized differently the second time it was asked for its members.
    #[error("the typed record changed while it was written")]
    ChangedWhileWritten,
    /// The bytes hold a valid record that is not in the canonical form of RFC 8785.
    #[error("the record is valid but not in canonical form")]
    NotCanonical,
    /// An integer beyond the safe JSON number range; a 64-bit value is written as a decimal string.
    #[error("the integer {magnitude} is beyond the safe JSON number range")]
    UnsafeInteger {
        /// Whether the integer is negative.
        negative: bool,
        /// Absolute value of the integer.
        magnitude: super::DiagnosticNumber<u128>,
    },
}
