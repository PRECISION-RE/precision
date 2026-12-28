use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_journal::DerivedRecipe;

/// Validated selected recipe and its original tentative retry identity.
#[derive(bon::Builder)]
pub(super) struct PreparedSelectedAnalysis {
    pub namespace: NamespaceId,
    pub witness: InputIdentity,
    pub recipe: DerivedRecipe,
}

impl PreparedSelectedAnalysis {
    pub(super) fn reserve(
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<(), crate::OperationError> {
        budget
            .charge_payload(size_of::<Result<Self, crate::OperationError>>())
            .map_err(crate::NativeProducerError::from)
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_pass_host::{PassBudget, PassStop};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    #[test]
    fn retained_preparation_result_overlaps_the_original_sibling_account() {
        let frame_bytes =
            size_of::<Result<PreparedSelectedAnalysis, crate::OperationError>>() as u64;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(frame_bytes + 32)
            .build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        budget.charge_payload(32).unwrap();
        PreparedSelectedAnalysis::reserve(&mut budget).unwrap();
        assert!(matches!(budget.charge_payload(1), Err(PassStop::Bound(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted }
        )) if limit == frame_bytes + 32 && attempted == frame_bytes + 33));
    }
}
