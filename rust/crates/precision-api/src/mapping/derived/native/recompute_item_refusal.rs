use super::admission::{NativeRefusalReservation, PreparedNativeRefusal};
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::OperationError;
use precision_resource_bounds::ResourceRunOwner;

/// Original item refusal backing before or after its single formatting pass.
#[derive(Debug)]
pub(super) enum RecomputeItemRefusal {
    Reserved(NativeRefusalReservation),
    Prepared(PreparedNativeRefusal),
}

impl RecomputeItemRefusal {
    pub(super) fn with_view<R>(
        &mut self,
        cause: &OperationError,
        budget: &mut precision_pass_host::PassBudget<'_>,
        visitor: impl FnOnce(
            wire::NativeOperationRefusalView<'_>,
            &mut precision_pass_host::PassBudget<'_>,
        ) -> R,
    ) -> Result<R, OperationError> {
        match self {
            Self::Reserved(reservation) => reservation.with_view(cause, budget, visitor),
            Self::Prepared(refusal) => refusal.with_view(budget, visitor),
        }
    }

    pub(super) fn complete(
        self,
        cause: &OperationError,
        owner: &ResourceRunOwner,
    ) -> Result<wire::NativeOperationRefusal, OperationError> {
        match self {
            Self::Reserved(reservation) => reservation.project(cause, owner),
            Self::Prepared(refusal) => refusal.complete(owner),
        }
    }
}
