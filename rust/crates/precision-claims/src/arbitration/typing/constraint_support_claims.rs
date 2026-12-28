use precision_resource_bounds::ResourceAdmission;

use super::super::scoped_data_type_support::ScopedDataTypeSupport;
use super::super::scoped_fixed_support::ScopedFixedSupport;
use super::ScopedConstraintDefinitions;
use crate::{ClaimId, PrototypeAssertion};

/// Ordered claim identities retained by contextual supports.
pub(in crate::arbitration) trait ConstraintSupportClaims {
    fn claims(&self) -> &[ClaimId];
}

impl<A: ResourceAdmission + ?Sized> ConstraintSupportClaims
    for ScopedFixedSupport<'_, '_, A, PrototypeAssertion>
{
    fn claims(&self) -> &[ClaimId] {
        self.claims()
    }
}

impl<A: ResourceAdmission + ?Sized> ConstraintSupportClaims for ScopedDataTypeSupport<'_, '_, A> {
    fn claims(&self) -> &[ClaimId] {
        self.claims()
    }
}

/// Reads one ordered participant source without copying its identities.
pub(in crate::arbitration) fn claim_at<
    A: ResourceAdmission + ?Sized,
    S: ConstraintSupportClaims,
>(
    declarations: &[S],
    evidence: &[S],
    definitions: &ScopedConstraintDefinitions<'_, '_, A>,
    index: usize,
    cursor: usize,
) -> Option<ClaimId> {
    if let Some(support) = declarations.get(index) {
        return support.claims().get(cursor).copied();
    }
    let index = index - declarations.len();
    if let Some(support) = evidence.get(index) {
        return support.claims().get(cursor).copied();
    }
    let index = index - evidence.len();
    definitions
        .properties()
        .get(index)?
        .support()
        .claims()
        .get(cursor)
        .copied()
}
