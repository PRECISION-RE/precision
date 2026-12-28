use super::super::AnalysisRevisionMapping;
use super::admission::NativeProjectionAdmission;
use super::parameters::NativeParameters;
use crate::mapping::EvidenceInputMapping;
use crate::{ElementMapping, ErrorCodes, RequestValidation};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::NamespaceId;
use precision_clock::Clock;
use precision_contract::precision::{analysis::v1 as wire, annotation::v1 as annotation};
use precision_journal::RecoveryConfirmation;
use precision_operations::NativeProducerError;
use precision_pass_host::PassBudget;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use std::sync::Arc;

/// Shared native request admission and exact expected-view parsing.
pub(crate) struct NativeInputMapping;

impl NativeInputMapping {
    pub(crate) fn parameters(
        message: &wire::NativeAnalysisParameters,
        bounds: &ResourceBounds,
        clock: &Arc<dyn Clock>,
    ) -> Result<NativeParameters, connectrpc::ConnectError> {
        RequestValidation::check(message)?;
        let admission = || -> Result<(), NativeProducerError> {
            bounds
                .check(ResourceBound::EntryCount, message.entry_points.len() as u64)
                .map_err(precision_pass_host::PassStop::from)?;
            let context = NativeProjectionAdmission::context(bounds, Arc::clone(clock));
            let mut budget = PassBudget::new(&context);
            budget.charge_storage::<wire::NativeAnalysisParameters>(message.input.len())?;
            budget.charge_storage::<NativeParameters>(0)?;
            for _ in &message.entry_points {
                budget.charge_storage::<u64>(0)?;
                budget.charge_storage::<VirtualAddress>(0)?;
            }
            Ok(())
        };
        admission().map_err(|cause| ErrorCodes::of(cause.into()))?;
        Ok(NativeParameters::builder()
            .input(ElementMapping::input(&message.input)?)
            .additional_entries(
                message
                    .entry_points
                    .iter()
                    .copied()
                    .map(VirtualAddress::new)
                    .collect(),
            )
            .minimum_string_characters(
                message
                    .minimum_string_characters
                    .unwrap_or(precision_static_analysis::DEFAULT_MINIMUM_STRING_CHARACTERS),
            )
            .build())
    }

    pub(crate) fn revision(
        revision: &annotation::AnalysisRevision,
    ) -> Result<precision_journal::AnalysisRevision, connectrpc::ConnectError> {
        AnalysisRevisionMapping::parse(revision)
    }

    pub(crate) fn namespace(identity: &str) -> Result<NamespaceId, connectrpc::ConnectError> {
        identity.parse().map(NamespaceId::new).map_err(|cause| {
            connectrpc::ConnectError::new(
                connectrpc::ErrorCode::InvalidArgument,
                "the analysis namespace identity is invalid",
            )
            .with_source(cause)
        })
    }

    /// The recovery confirmation a request names: the namespace, the candidate digest and the evidence address.
    ///
    /// # Errors
    /// `InvalidArgument` naming the identity that does not parse.
    pub(crate) fn recovery_confirmation(
        message: &wire::ConfirmRecoveredNativeAnalysisRequest,
    ) -> Result<RecoveryConfirmation, connectrpc::ConnectError> {
        let candidate = message
            .candidate_content_digest
            .parse::<InputIdentity>()
            .map_err(|cause| {
                connectrpc::ConnectError::new(
                    connectrpc::ErrorCode::InvalidArgument,
                    "the candidate content digest is invalid",
                )
                .with_source(cause)
            })?;
        Ok(RecoveryConfirmation::builder()
            .namespace(Self::namespace(&message.namespace_id)?)
            .candidate(candidate)
            .evidence(EvidenceInputMapping::address(&message.evidence_address)?)
            .build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::InputIdentity;
    use precision_clock::{Clock, SteppingClock};
    use std::time::Duration;

    fn parameters_message() -> wire::NativeAnalysisParameters {
        wire::NativeAnalysisParameters {
            input: InputIdentity::of_content(b"parameter admission fixture").to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn parameter_admission_refuses_once_the_clock_spends_the_budget() {
        let bounds = ResourceBounds::builder().pass_time_budget_ms(1).build();
        let clock: Arc<dyn Clock> = Arc::new(SteppingClock::new(Duration::from_secs(1)));

        let Err(error) = NativeInputMapping::parameters(&parameters_message(), &bounds, &clock)
        else {
            panic!("admission must refuse once its deadline is spent")
        };

        assert_eq!(error.code, connectrpc::ErrorCode::DeadlineExceeded);
    }

    #[test]
    fn parameter_admission_is_accepted_within_the_budget() {
        let bounds = ResourceBounds::default();
        let clock: Arc<dyn Clock> = Arc::new(SteppingClock::new(Duration::from_secs(1)));

        assert!(NativeInputMapping::parameters(&parameters_message(), &bounds, &clock).is_ok());
    }
}
