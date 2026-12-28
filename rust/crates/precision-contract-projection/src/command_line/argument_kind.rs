/// The type of the value of a command line argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgumentKind {
    /// A text.
    Text,
    /// Bytes, given as base64 text.
    Bytes,
    /// A boolean.
    Boolean,
    /// A signed integer of 32 bits.
    Signed32,
    /// An unsigned integer of 32 bits.
    Unsigned32,
    /// A signed integer of 64 bits.
    Signed64,
    /// An unsigned integer of 64 bits, such as an address.
    Unsigned64,
    /// A floating-point number of 32 bits.
    Float,
    /// A floating-point number of 64 bits.
    Double,
    /// One of the named values of an enum.
    Enumeration(Vec<String>),
    /// A message, given as JSON text; holds its full name.
    Message(String),
}
