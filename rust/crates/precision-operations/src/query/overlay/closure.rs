use std::collections::BTreeSet;

use precision_binary_model::StageAddress;
use precision_claims::ClaimId;

/// A closed set of destinations of one source and relation: every destination it leaves out is excluded.
#[derive(Debug)]
pub(in crate::query) struct Closure {
    pub(in crate::query) members: BTreeSet<StageAddress>,
    pub(in crate::query) claims: Vec<ClaimId>,
}
