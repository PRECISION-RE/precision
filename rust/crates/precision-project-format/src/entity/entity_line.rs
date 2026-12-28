use precision_claims::Claim;
use serde::Serialize;

use crate::MergeRecord;

/// Borrowed canonical line without changing the claim wire shape.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum EntityLine<'a> {
    Claim(&'a Claim),
    Merge(&'a MergeRecord),
}
