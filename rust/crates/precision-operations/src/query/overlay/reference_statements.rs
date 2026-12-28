use std::collections::{BTreeMap, BTreeSet};

use precision_claims::{ClaimId, CrossReferenceKind};

/// The effective claims about one relation of one source and destination.
#[derive(Debug, Default)]
pub(in crate::query) struct RelationStatements {
    pub(in crate::query) stating: BTreeSet<ClaimId>,
    pub(in crate::query) excluding: BTreeSet<ClaimId>,
    pub(in crate::query) contested: BTreeSet<ClaimId>,
    /// The contested claims that state the relation.
    pub(in crate::query) tied_inclusions: BTreeSet<ClaimId>,
}

impl RelationStatements {
    /// Every claim that states the relation, whether its own fact settles it or not.
    pub(in crate::query) fn statements(&self) -> impl Iterator<Item = ClaimId> + '_ {
        self.stating.iter().chain(&self.tied_inclusions).copied()
    }
}

/// The effective claims about one source and destination, by relation.
#[derive(Debug, Default)]
pub(in crate::query) struct ReferenceStatements {
    pub(in crate::query) relations: BTreeMap<CrossReferenceKind, RelationStatements>,
    /// Whether switch targets state the destination, which names the row a case of a switch.
    pub(in crate::query) switch_case: bool,
}

impl ReferenceStatements {
    /// Whether a claim states the reference, or claims tie about it, so it is a row of its own.
    pub(in crate::query) fn states_a_reference(&self) -> bool {
        self.relations
            .values()
            .any(|statements| !statements.stating.is_empty() || !statements.contested.is_empty())
    }
}
