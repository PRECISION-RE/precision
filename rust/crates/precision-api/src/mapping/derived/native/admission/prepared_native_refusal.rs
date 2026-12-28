use super::super::response_capacity_mapping::NativeResponseCapacityMapping;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::{NativeProducerError, OperationError};
use precision_resource_bounds::{ResourceRunOwner, ResourceText};

/// Complete formatted refusal retained in its original opaque prepaid backing.
#[derive(Debug, bon::Builder)]
pub(in crate::mapping::derived::native) struct PreparedNativeRefusal {
    code: ResourceText,
    message: ResourceText,
    #[builder(default)]
    response_capacity: buffa::MessageField<
        wire::NativeResponseCapacityDetails,
        buffa::Inline<wire::NativeResponseCapacityDetails>,
    >,
}

impl PreparedNativeRefusal {
    /// Public content borrowed within its original opaque prepaid backing.
    pub(in crate::mapping::derived::native) fn with_view<R>(
        &self,
        budget: &mut precision_pass_host::PassBudget<'_>,
        visitor: impl FnOnce(
            wire::NativeOperationRefusalView<'_>,
            &mut precision_pass_host::PassBudget<'_>,
        ) -> R,
    ) -> Result<R, OperationError> {
        self.code.with_content(|code| {
            self.message.with_content(|message| {
                NativeResponseCapacityMapping::with_refusal_view(
                    code,
                    message,
                    &self.response_capacity,
                    budget,
                    visitor,
                )
            })
        })
    }

    pub(in crate::mapping::derived::native) fn complete(
        self,
        owner: &ResourceRunOwner,
    ) -> Result<wire::NativeOperationRefusal, OperationError> {
        let code = owner
            .complete_text(self.code)
            .map_err(NativeProducerError::from)?;
        let message = owner
            .complete_text(self.message)
            .map_err(NativeProducerError::from)?;
        Ok(wire::NativeOperationRefusal {
            code,
            message,
            response_capacity: self.response_capacity,
            ..Default::default()
        })
    }
}
