/// The kind of one ordinal row of a namespace: its reads, its references, its return reads, return queries or refusals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceKind {
    /// Read observations of the execution view.
    Read,
    /// Qualified instruction references.
    Reference,
    /// Return addresses read by the qualification.
    ReturnRead,
    /// Return queries of the qualification.
    ReturnQuery,
    /// Qualification refusals.
    Refusal,
}
