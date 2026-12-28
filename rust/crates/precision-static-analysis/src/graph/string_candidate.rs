use super::{DataReference, StringEncoding};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use serde::{Deserialize, Serialize};

/// Terminated string reached by decoded address evidence.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
pub struct StringCandidate {
    /// First byte of the referenced text.
    pub address: VirtualAddress,
    /// Encoding used to interpret the bytes.
    pub encoding: StringEncoding,
    /// Decoded text without its terminator.
    pub text: String,
    /// Instructions carrying this address, with their evidence class.
    pub references: Vec<DataReference>,
}
