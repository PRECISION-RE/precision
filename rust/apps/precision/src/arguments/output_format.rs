use clap::ValueEnum;

/// How the answer of an operation is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum OutputFormat {
    /// The view a person reads: a listing for an answer that shows code, hexadecimal JSON for every other.
    Text,
    /// Indented JSON in which the addresses are written in hexadecimal.
    Hexadecimal,
    /// The `ProtoJSON` the server wrote, byte for byte.
    Json,
}
