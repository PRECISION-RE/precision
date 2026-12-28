/// What supports a statement of an answer: the report, or the effective decision of claims about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowSupport {
    /// The report alone records it.
    ReportCandidate,
    /// Effective claims state it, and none excludes it.
    Claimed,
    /// An effective claim excludes it and outranks every claim that states it.
    Excluded,
    /// Claims that are not arbitrated against each other, or tie, disagree about it.
    Contested,
}
