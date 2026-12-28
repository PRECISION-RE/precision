/// Certainty of one read's relation to one prospective output provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DependencyRelation {
    /// The explicit provider or its trusted output scope intersects the read.
    Dependency,
    /// The read is independent of this provider's output.
    Independent,
    /// Provider output scope is insufficient to decide the relation.
    Unresolved,
}
