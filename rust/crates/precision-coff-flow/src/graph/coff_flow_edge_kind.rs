/// Relationship between original section-relative instruction coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffFlowEdgeKind {
    /// Ordinary continuation within the rooted hypothesis.
    Fallthrough,
    /// Direct conditional or unconditional branch.
    Branch,
    /// Separate callee relation, excluded from rooted traversal.
    Call,
    /// Absolute address entry of a dispatch table that the dispatch jump may take.
    TableEntry,
}
