use serde::{Deserialize, Serialize};
/// Encoding of a terminated string candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StringEncoding {
    /// Printable seven-bit bytes.
    Ascii,
    /// Little-endian UTF-16, including valid surrogate pairs.
    Utf16Le,
}
