use super::super::error::ReservedStringError;
use super::super::response_capacity_mapping::NativeResponseCapacityMapping;
use super::{
    prepared_native_refusal::PreparedNativeRefusal, reserved_string_writer::ReservedStringWriter,
};
use crate::ErrorCodes;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassBudget;
use precision_resource_bounds::{ResourceBound, ResourceRunOwner, ResourceText};

/// One complete public refusal's fixed storage and two prepaid field capacities.
#[derive(Debug, bon::Builder)]
pub(in crate::mapping::derived::native) struct NativeRefusalReservation {
    code: ResourceText,
    message: ResourceText,
    #[builder(default)]
    prepared: bool,
    failure: Option<ReservedStringError>,
    #[builder(default)]
    response_capacity: buffa::MessageField<
        wire::NativeResponseCapacityDetails,
        buffa::Inline<wire::NativeResponseCapacityDetails>,
    >,
    #[builder(default)]
    capacity_assigned: bool,
}

impl NativeRefusalReservation {
    /// Global capacity metadata and namespace backing reserved before execution.
    pub(in crate::mapping::derived::native) fn reserve_global(
        budget: &mut PassBudget<'_>,
        maximum: u64,
    ) -> Result<Self, OperationError> {
        let mut reservation = Self::reserve_with_message_maximum(budget, maximum)?;
        budget
            .charge_payload(size_of::<wire::NativeResponseCapacityDetails>())
            .map_err(NativeProducerError::from)?;
        reservation.response_capacity = wire::NativeResponseCapacityDetails {
            namespace_id: super::super::reply_storage::NativeReplyStorage::namespace_buffer(
                budget,
            )?,
            ..Default::default()
        }
        .into();
        Ok(reservation)
    }

    /// Records the actual guaranteed-outcome refusal without replacing its resource cause.
    pub(in crate::mapping::derived::native) fn guaranteed_capacity(
        &mut self,
        cause: &super::super::error::NativeResponseCapacityError,
    ) -> Result<(), OperationError> {
        let details = self.response_capacity.as_option_mut().ok_or_else(|| {
            NativeProducerError::from(
                super::super::error::NativeProjectionError::CapacityDetailsMissing,
            )
        })?;
        details.namespace_id.clear();
        cause
            .namespace
            .identity()
            .with_hexadecimal_text(|text| details.namespace_id.push_str(text));
        NativeResponseCapacityMapping::populate(details, cause);
        details.phase = wire::NativeResponseCapacityPhase::GuaranteedOutcome.into();
        self.capacity_assigned = true;
        Ok(())
    }

    /// Retained capacity-detail storage admitted before a candidate can execute.
    pub(in crate::mapping::derived::native) fn reserve_candidate(
        namespace: precision_claims::NamespaceId,
        budget: &mut PassBudget<'_>,
        maximum: u64,
    ) -> Result<Self, OperationError> {
        let mut reservation = Self::reserve_with_message_maximum(budget, maximum)?;
        budget
            .charge_payload(size_of::<wire::NativeResponseCapacityDetails>())
            .map_err(NativeProducerError::from)?;
        let namespace_id =
            super::super::reply_storage::NativeReplyStorage::namespace_text(namespace, budget)?;
        let response_capacity = wire::NativeResponseCapacityDetails {
            namespace_id,
            ..Default::default()
        }
        .into();
        reservation.response_capacity = response_capacity;
        Ok(reservation)
    }

    pub(in crate::mapping::derived::native) fn reserve(
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, OperationError> {
        Self::reserve_with_message_maximum(budget, u64::MAX)
    }

    pub(in crate::mapping::derived::native) fn reserve_with_message_maximum(
        budget: &mut PassBudget<'_>,
        maximum: u64,
    ) -> Result<Self, OperationError> {
        budget
            .charge::<wire::NativeOperationRefusal>(0)
            .map_err(NativeProducerError::from)?;
        budget
            .charge_storage::<Self>(0)
            .map_err(NativeProducerError::from)?;
        Ok(Self::builder()
            .code(
                budget
                    .reserve_payload_bound_up_to(
                        ResourceBound::ProjectRecordSize,
                        ErrorCodes::maximum_code_bytes(),
                    )
                    .map_err(NativeProducerError::from)?
                    .into_text()
                    .map_err(NativeProducerError::from)?,
            )
            .message(
                budget
                    .reserve_payload_bound_up_to(ResourceBound::ProjectRecordSize, maximum)
                    .map_err(NativeProducerError::from)?
                    .into_text()
                    .map_err(NativeProducerError::from)?,
            )
            .build())
    }

    pub(in crate::mapping::derived::native) fn project(
        self,
        error: &OperationError,
        owner: &ResourceRunOwner,
    ) -> Result<wire::NativeOperationRefusal, OperationError> {
        self.prepare(error)?.complete(owner)
    }

    pub(in crate::mapping::derived::native) fn prepare(
        mut self,
        error: &OperationError,
    ) -> Result<PreparedNativeRefusal, OperationError> {
        self.prepare_once(error)?;
        Ok(PreparedNativeRefusal::builder()
            .code(self.code)
            .message(self.message)
            .response_capacity(self.response_capacity)
            .build())
    }

    pub(in crate::mapping::derived::native) fn with_view<R>(
        &mut self,
        error: &OperationError,
        budget: &mut PassBudget<'_>,
        visitor: impl FnOnce(wire::NativeOperationRefusalView<'_>, &mut PassBudget<'_>) -> R,
    ) -> Result<R, OperationError> {
        self.prepare_once(error)?;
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

    fn prepare_once(&mut self, error: &OperationError) -> Result<(), OperationError> {
        if let Some(cause) = self.failure {
            return Err(cause.into());
        }
        if self.prepared {
            return Ok(());
        }
        let capacity_cause = NativeResponseCapacityMapping::source(error);
        if capacity_cause.is_some() && self.response_capacity.is_unset() {
            return Err(NativeProducerError::from(
                super::super::error::NativeProjectionError::CapacityDetailsMissing,
            )
            .into());
        }
        let prepared = (|| -> Result<(), ReservedStringError> {
            ReservedStringWriter::builder()
                .text(&mut self.code)
                .build()
                .prepare(ErrorCodes::code(error).as_str())?;
            ReservedStringWriter::builder()
                .text(&mut self.message)
                .build()
                .prepare(ErrorCodes::public_diagnostic(error))?;
            Ok(())
        })();
        if let Err(cause) = prepared {
            self.failure = Some(cause);
            return Err(cause.into());
        }
        if let Some(cause) = capacity_cause {
            let details = self.response_capacity.as_option_mut().ok_or_else(|| {
                NativeProducerError::from(
                    super::super::error::NativeProjectionError::CapacityDetailsMissing,
                )
            })?;
            NativeResponseCapacityMapping::populate(details, cause);
        } else if !self.capacity_assigned
            || !NativeResponseCapacityMapping::is_response_bound(error)
        {
            self.response_capacity = buffa::MessageField::default();
        }
        self.prepared = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::test_support::{bound, long_public_refusal};
    use super::super::NativeProjectionAdmission;
    use super::*;
    use precision_clock::{Clock, ManualClock};
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds};
    use std::sync::Arc;

    #[test]
    fn measured_refusal_formats_once_and_keeps_original_completion_after_exhaustion() {
        #[derive(Debug)]
        struct Counted(Arc<std::sync::atomic::AtomicUsize>);
        impl std::fmt::Display for Counted {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                assert_eq!(self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst), 0);
                formatter.write_str("original source detail")
            }
        }
        impl std::error::Error for Counted {}
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let cause = OperationError::InputUnreadable {
            path: "measured-input".into(),
            source: std::io::Error::other(Counted(Arc::clone(&calls))),
        };
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(256)
            .pass_memory_bytes(2048)
            .build();
        let (owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let mut reservation = NativeRefusalReservation::reserve(&mut budget).unwrap();
        for _ in 0..2 {
            reservation
                .with_view(&cause, &mut budget, |view, _| {
                    assert_eq!(view.code, "failed_precondition");
                    assert_eq!(
                        view.message,
                        "the input file measured-input cannot be read: original source detail"
                    );
                })
                .unwrap();
        }
        while budget.charge_payload(1).is_ok() {}
        let refusal = reservation.project(&cause, &owner).unwrap();
        assert_eq!(
            refusal.message,
            "the input file measured-input cannot be read: original source detail"
        );
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(budget.charge_payload(1).is_err());
    }

    #[test]
    fn failed_measurement_never_replays_or_substitutes_the_original_prepaid_cause() {
        let cause = long_public_refusal();
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(1024)
            .build();
        let (owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let mut reservation = NativeRefusalReservation::reserve(&mut budget).unwrap();
        let mut reached = false;
        let first = reservation
            .with_view(&cause, &mut budget, |_, _| reached = true)
            .unwrap_err();
        assert!(!reached);
        let first = *bound(&ErrorCodes::of(first));
        assert!(
            matches!(first, ResourceBoundError::LimitReached { bound: ResourceBound::ProjectRecordSize, limit: 1024, attempted } if attempted > 1024)
        );
        let second = reservation
            .with_view(&cause, &mut budget, |_, _| reached = true)
            .unwrap_err();
        assert!(!reached);
        assert_eq!(*bound(&ErrorCodes::of(second)), first);
        let completion = reservation.project(&cause, &owner).unwrap_err();
        assert_eq!(*bound(&ErrorCodes::of(completion)), first);
    }

    #[test]
    fn canonical_code_capacity_does_not_reserve_a_second_whole_diagnostic() {
        const RECORD_BYTES: u64 = 1024;
        const MEMORY_BYTES: u64 = RECORD_BYTES * 2 - 1;
        let low_bounds = ResourceBounds::builder()
            .pass_memory_bytes(1536)
            .project_record_size_bytes(RECORD_BYTES)
            .build();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &low_bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let refused = NativeRefusalReservation::reserve(&mut budget).unwrap_err();
        assert!(
            matches!(bound(&ErrorCodes::of(refused)), ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 1536, attempted } if *attempted > 1536)
        );
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(MEMORY_BYTES)
            .project_record_size_bytes(RECORD_BYTES)
            .build();
        let (owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let reserved = NativeRefusalReservation::reserve(&mut budget).unwrap();
        while budget.charge_payload(1).is_ok() {}
        let original = OperationError::PolicyRequiresHuman;
        let projected = reserved.project(&original, &owner).unwrap();
        assert_eq!(projected.code, "permission_denied");
        assert_eq!(projected.message, ErrorCodes::public_message(&original));
        assert!(matches!(
            budget.charge_payload(1),
            Err(precision_pass_host::PassStop::Bound(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit,
                    attempted,
                }
            )) if limit == MEMORY_BYTES && attempted == MEMORY_BYTES + 1
        ));
    }

    #[test]
    fn prepaid_public_refusal_survives_original_memory_exhaustion_without_reset() {
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(2048)
            .project_record_size_bytes(256)
            .build();
        let (owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let reserved = NativeRefusalReservation::reserve(&mut budget).unwrap();
        while budget.charge_payload(1).is_ok() {}
        let original = OperationError::PolicyRequiresHuman;
        let projected = reserved.project(&original, &owner).unwrap();
        assert_eq!(projected.code, "permission_denied");
        assert_eq!(projected.message, ErrorCodes::public_message(&original));
        assert!(budget.charge_payload(1).is_err());
    }

    #[test]
    fn expired_execution_retains_prepaid_masked_completion_and_no_new_credit() {
        let bounds = ResourceBounds::builder()
            .pass_time_budget_ms(100)
            .project_record_size_bytes(256)
            .build();
        let clock = Arc::new(ManualClock::new());
        let (owner, context) =
            NativeProjectionAdmission::owned_context(&bounds, Arc::clone(&clock) as Arc<dyn Clock>);
        let mut budget = PassBudget::new(&context);
        let reserved = NativeRefusalReservation::reserve(&mut budget).unwrap();
        clock.advance(bounds.pass_time_budget());
        assert!(budget.checkpoint().is_err());
        assert!(NativeRefusalReservation::reserve(&mut budget).is_err());
        let original = OperationError::State {
            path: std::path::PathBuf::from("private-state"),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "private-cause"),
        };
        let projected = reserved.project(&original, &owner).unwrap();
        assert_eq!(projected.code, "internal");
        assert_eq!(projected.message, ErrorCodes::public_message(&original));
        assert!(!projected.message.contains("private"));
    }

    #[test]
    fn original_record_limit_refuses_full_diagnostic_and_lifted_capacity_keeps_all_text() {
        let original = long_public_refusal();
        for limit in [1024, 65536] {
            let bounds = ResourceBounds::builder()
                .project_record_size_bytes(limit)
                .build();
            let (owner, context) = NativeProjectionAdmission::owned_context(
                &bounds,
                Arc::new(precision_clock::SystemClock),
            );
            let mut budget = PassBudget::new(&context);
            let reserved = NativeRefusalReservation::reserve(&mut budget).unwrap();
            let projected = reserved.project(&original, &owner).map_err(ErrorCodes::of);
            if limit == 1024 {
                let error = projected.unwrap_err();
                assert_eq!(error.code, connectrpc::ErrorCode::ResourceExhausted);
                assert!(matches!(
                    bound(&error),
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::ProjectRecordSize,
                        limit: 1024,
                        ..
                    }
                ));
            } else {
                let projected = projected.unwrap();
                assert_eq!(projected.message, ErrorCodes::public_message(&original));
                assert!(projected.message.ends_with("complete source detail"));
            }
        }
    }

    #[test]
    fn prepaid_diagnostic_and_budget_debug_hide_the_configured_record_capacity() {
        let mut observations = Vec::new();
        for capacity in [256, 257] {
            let bounds = ResourceBounds::builder()
                .pass_memory_bytes(2048)
                .project_record_size_bytes(capacity)
                .build();
            let (owner, context) = NativeProjectionAdmission::owned_context(
                &bounds,
                Arc::new(precision_clock::SystemClock),
            );
            let mut budget = PassBudget::new(&context);
            let reserved = NativeRefusalReservation::reserve(&mut budget).unwrap();
            observations.push((
                format!("{budget:?}"),
                format!("{budget:#?}"),
                format!("{reserved:?}"),
                format!("{reserved:#?}"),
            ));
            let output = reserved
                .project(&OperationError::PolicyRequiresHuman, &owner)
                .unwrap();
            assert_eq!(output.code, "permission_denied");
            context.resources().validate_publication().unwrap();
        }
        assert_eq!(observations.first(), observations.last());
    }
    #[test]
    fn a_different_projection_owner_cannot_extract_original_prepaid_text() {
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(128)
            .build();
        let (_owner, context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let (wrong_owner, _wrong_context) = NativeProjectionAdmission::owned_context(
            &bounds,
            Arc::new(precision_clock::SystemClock),
        );
        let mut budget = PassBudget::new(&context);
        let reserved = NativeRefusalReservation::reserve(&mut budget).unwrap();
        let refusal = reserved
            .project(&OperationError::PolicyRequiresHuman, &wrong_owner)
            .unwrap_err();
        assert!(matches!(
            &refusal,
            OperationError::NativeProducer(NativeProducerError::PrepaidText(
                precision_resource_bounds::ResourceTextError::OwnerMismatch
            ))
        ));
        let projected = ErrorCodes::of(refusal);
        assert_eq!(projected.code, connectrpc::ErrorCode::Internal);
    }
}
