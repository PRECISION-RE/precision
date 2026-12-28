/// Attention status of current evidence without a fabricated resolution decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAttention {
    /// Current evidence has no exact retained acknowledgement.
    Open,
    /// At least one retained acknowledgement matches the exact current evidence.
    Acknowledged,
}
