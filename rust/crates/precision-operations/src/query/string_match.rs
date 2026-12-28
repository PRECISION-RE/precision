use precision_binary_model::VirtualAddress;
use precision_static_analysis::StringEncoding;

/// One string of a report that a search keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StringMatch<'a> {
    /// Runtime address of the first byte of the text.
    pub address: VirtualAddress,
    /// Encoding the bytes are read in.
    pub encoding: StringEncoding,
    /// Decoded text without its terminator.
    pub text: &'a str,
    /// Instructions that carry the address.
    pub referencing_instructions: u64,
}
