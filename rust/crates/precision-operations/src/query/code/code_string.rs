use precision_static_analysis::StringEncoding;

/// A string of the report at an address an instruction refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeString {
    /// Encoding the bytes are read in.
    pub encoding: StringEncoding,
    /// Decoded text without the terminator.
    pub text: String,
}
