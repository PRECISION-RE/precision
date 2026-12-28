//! Constants of the version-control interface: the names of the trailers a checkpoint commit carries.

/// Trailer naming the surface that made the changes of a checkpoint.
pub const TRAILER_CLIENT: &str = "Precision-Client";

/// Trailer telling whether an LLM took part in the changes of a checkpoint.
pub const TRAILER_LLM_PRESENCE: &str = "Precision-Llm-Presence";

/// Trailer naming the model the client declared.
pub const TRAILER_MODEL: &str = "Precision-Model";

/// Trailer telling whether a human or the LLM made the decisions of a checkpoint.
pub const TRAILER_DECISION_ORIGIN: &str = "Precision-Decision-Origin";

/// Trailer naming the first and the last journal entry a checkpoint covers, written `first-last`.
pub const TRAILER_JOURNAL_RANGE: &str = "Precision-Journal-Range";

/// Trailer naming the version of the project format the checkpoint was written in.
pub const TRAILER_FORMAT: &str = "Precision-Format";

/// Trailer naming the full revision whose reachable merges were completely evaluated.
pub const TRAILER_EVALUATED: &str = "Precision-Evaluated";

/// Prefix shared by every trailer of Precision.
pub const TRAILER_PREFIX: &str = "Precision-";

/// Separator between a trailer key and its value.
pub const TRAILER_SEPARATOR: &str = ": ";

/// Length in hexadecimal digits of a SHA-1 object name.
pub const SHA1_HEX_DIGITS: usize = 40;

/// Length in hexadecimal digits of a SHA-256 object name.
pub const SHA256_HEX_DIGITS: usize = 64;
