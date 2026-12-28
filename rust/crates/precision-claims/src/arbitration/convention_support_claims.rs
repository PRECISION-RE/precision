use precision_resource_bounds::ResourceAdmission;

use super::scoped_convention_support::ScopedConventionSupport;
use crate::ClaimId;

/// Merges ordered convention support identities without duplicating a claim.
pub(super) fn next_claim<A: ResourceAdmission + ?Sized, E>(
    first: &[ScopedConventionSupport<'_, '_, A>],
    second: &[ScopedConventionSupport<'_, '_, A>],
    cursors: &mut [usize],
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<Option<ClaimId>, E> {
    super::ordered_identity_merge::next(
        cursors,
        &|index, cursor| {
            let support = if index < first.len() {
                first.get(index)
            } else {
                second.get(index - first.len())
            }?;
            support.claims().get(cursor).copied()
        },
        checkpoint,
    )
}
