use std::sync::Arc;
use std::time::Duration;

use precision_clock::{Deadline, SteppingClock};
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_project_format::EmissionError;
use precision_resource_bounds::{
    ResourceBound, ResourceBoundError, ResourceBounds, ResourceRunOwner,
};

use super::super::charge_retained;
use super::{NativeProducerError, context};

#[path = "unserialized_text.rs"]
mod unserialized_text;
use unserialized_text::UnserializedText;

#[test]
fn listing_retention_counts_without_a_serde_capture_and_refuses_large_logical_storage() {
    let text = "a".repeat(32_768);
    let item = UnserializedText(&text);
    let limited = context(ResourceBounds::builder().pass_memory_bytes(1024).build());
    let mut budget = PassBudget::new(&limited);
    budget.charge_payload(32).unwrap();
    let error = charge_retained(&item, &mut budget).unwrap_err();
    assert!(
        matches!(error, NativeProducerError::Coordination(PassStop::Bound(
        ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: 1024, attempted }
    )) if attempted > text.len() as u64)
    );
    let ample = context(ResourceBounds::builder().pass_memory_bytes(131_072).build());
    let mut budget = PassBudget::new(&ample);
    budget.charge_payload(32).unwrap();
    charge_retained(&item, &mut budget).unwrap();
}

#[test]
fn listing_count_keeps_the_original_deadline_instead_of_a_generic_emission_stop() {
    let bounds = ResourceBounds::builder().pass_time_budget_ms(1).build();
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&crate::native::retention_declarations())
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_with(
            Arc::new(SteppingClock::new(Duration::from_millis(1))),
            bounds.pass_time_budget(),
        ))
        .build();
    let error = charge_retained(
        &UnserializedText("actual payload"),
        &mut PassBudget::new(&context),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        NativeProducerError::Coordination(PassStop::DeadlineReached)
    ));
    assert!(owner.validate_publication().is_err());
}

#[test]
fn listing_identity_keeps_exact_numeric_qualification() {
    let value = u64::try_from(precision_decimal_integer::MAX_SAFE_JSON_INTEGER).unwrap() + 1;
    let context = context(ResourceBounds::default());
    let error = charge_retained(&value, &mut PassBudget::new(&context)).unwrap_err();
    assert!(matches!(error, NativeProducerError::ListingEmission(
        EmissionError::UnsafeInteger { negative: false, magnitude }
    ) if magnitude == value));
}
