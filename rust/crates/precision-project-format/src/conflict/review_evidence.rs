use std::collections::BTreeSet;

use precision_claims::{Claim, Conflict, KindPolicy};
use serde::Serialize;

use super::examined_term::ExaminedTerm;

/// Borrowed complete evidence admitted to the canonical review revision codec.
///
/// The examined terms are a set ordered by semantic key, so identical terms enter once and their order is canonical.
#[derive(Serialize, bon::Builder)]
pub(super) struct ReviewEvidence<'a> {
    conflict: &'a Conflict,
    policy: &'a KindPolicy,
    claims: &'a [Claim],
    examined: &'a BTreeSet<ExaminedTerm>,
}
