/// Completion of borrowed entry visitation, independent of caller-owned typed outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisitOutcome {
    /// A point or greatest-key lookup found no entry.
    Absent,
    /// Every entry in the requested point or range was visited.
    Exhausted,
    /// The visitor stopped; this does not assert that another entry exists.
    Stopped,
}
