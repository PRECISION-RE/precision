use precision_claims::{ClaimId, CrossReferenceKind};

use super::RowSupport;

/// What supports one relation between the two ends of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationSupport {
    /// The relation: a call, a jump or a reference to data.
    pub relation: CrossReferenceKind,
    /// What supports it.
    pub support: RowSupport,
    /// Claims stating the relation, or disagreeing about it.
    pub claims: Vec<ClaimId>,
    /// Claims excluding it, those of a closed set included.
    pub excluding_claims: Vec<ClaimId>,
}
