/// Canonical codec contract requested by a caller.
///
/// A scoped wire value has the same spelling under both contracts.
/// It already describes the exact numbers, text and container members to emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmissionMode {
    /// Stored record form, identical to the record codec.
    Record,
    /// Identity form, identical to the identity codec.
    Identity,
}
