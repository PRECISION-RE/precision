use super::error::NativeResponseCapacityError;
use super::report_encoding_work::ReportEncodingWork;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::OperationError;
use precision_pass_host::PassStop;
use std::error::Error;

#[cfg(test)]
mod tests;

/// Typed response-capacity facts shared by status and prepaid completion.
pub(super) struct NativeResponseCapacityMapping;

impl NativeResponseCapacityMapping {
    pub(super) fn with_refusal_view<R>(
        code: &str,
        message: &str,
        details: &buffa::MessageField<
            wire::NativeResponseCapacityDetails,
            buffa::Inline<wire::NativeResponseCapacityDetails>,
        >,
        budget: &mut precision_pass_host::PassBudget<'_>,
        visitor: impl FnOnce(
            wire::NativeOperationRefusalView<'_>,
            &mut precision_pass_host::PassBudget<'_>,
        ) -> R,
    ) -> Result<R, OperationError> {
        if details.is_set() {
            budget
                .charge_storage::<wire::NativeResponseCapacityDetailsView<'_>>(0)
                .map_err(precision_operations::NativeProducerError::from)?;
        }
        Ok(visitor(
            wire::NativeOperationRefusalView {
                code,
                message,
                response_capacity: details
                    .as_option()
                    .map(Self::view)
                    .map_or_default(buffa::MessageFieldView::set),
                ..Default::default()
            },
            budget,
        ))
    }

    pub(super) fn source(error: &OperationError) -> Option<&NativeResponseCapacityError> {
        Self::find_source(error)
    }

    pub(super) fn is_response_bound(error: &OperationError) -> bool {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        matches!(
            Self::find_source::<ResourceBoundError>(error),
            Some(ResourceBoundError::LimitReached {
                bound: ResourceBound::ApiResponseSize,
                ..
            })
        )
    }

    fn find_source<T: Error + 'static>(error: &OperationError) -> Option<&T> {
        let mut source: Option<&(dyn Error + 'static)> = Some(error);
        while let Some(cause) = source {
            if let Some(capacity) = cause.downcast_ref::<T>() {
                return Some(capacity);
            }
            source = cause.source();
        }
        None
    }

    pub(super) fn populate(
        details: &mut wire::NativeResponseCapacityDetails,
        cause: &NativeResponseCapacityError,
    ) {
        details.server_limit_bytes = cause.server_limit;
        details.client_limit_bytes = cause.client_limit;
        details.effective_limit_bytes = cause.limit;
        details.committed_prefix_bytes = cause.prefix_bytes;
        details.terminal_reservation_bytes = cause.terminal_framed_bytes;
        details.residual_bytes = cause.residual_bytes;
        details.singleton_reservation_bytes = cause.singleton_bytes;
        details.cumulative_reservation_bytes = cause.cumulative_bytes;
        details.phase = wire::NativeResponseCapacityPhase::CandidateSuccess.into();
        details.scope = if cause.singleton_bytes > cause.limit {
            wire::NativeResponseCapacityScope::Singleton
        } else {
            wire::NativeResponseCapacityScope::Cumulative
        }
        .into();
    }

    pub(super) fn owned(error: &OperationError) -> Option<wire::NativeResponseCapacityDetails> {
        let cause = Self::source(error)?;
        let mut details = wire::NativeResponseCapacityDetails {
            namespace_id: cause.namespace.identity().to_string(),
            ..Default::default()
        };
        Self::populate(&mut details, cause);
        Some(details)
    }

    pub(super) fn view(
        details: &wire::NativeResponseCapacityDetails,
    ) -> wire::NativeResponseCapacityDetailsView<'_> {
        wire::NativeResponseCapacityDetailsView {
            namespace_id: &details.namespace_id,
            server_limit_bytes: details.server_limit_bytes,
            client_limit_bytes: details.client_limit_bytes,
            effective_limit_bytes: details.effective_limit_bytes,
            committed_prefix_bytes: details.committed_prefix_bytes,
            terminal_reservation_bytes: details.terminal_reservation_bytes,
            residual_bytes: details.residual_bytes,
            singleton_reservation_bytes: details.singleton_reservation_bytes,
            cumulative_reservation_bytes: details.cumulative_reservation_bytes,
            scope: details.scope,
            phase: details.phase,
            ..Default::default()
        }
    }

    pub(super) fn work(
        details: &wire::NativeResponseCapacityDetailsView<'_>,
        checkpoint: &mut dyn FnMut() -> Result<(), PassStop>,
    ) -> Result<ReportEncodingWork, super::error::NativeEncodingWorkError> {
        let mut work = ReportEncodingWork::default();
        work.message_slot(checkpoint)?;
        for value in [
            details.server_limit_bytes,
            details.effective_limit_bytes,
            details.committed_prefix_bytes,
            details.terminal_reservation_bytes,
            details.residual_bytes,
            details.singleton_reservation_bytes,
            details.cumulative_reservation_bytes,
        ] {
            if value != 0 {
                work.unsigned(value, checkpoint)?;
            }
        }
        if let Some(value) = details.client_limit_bytes {
            work.unsigned(value, checkpoint)?;
        }
        Ok(work)
    }
}
