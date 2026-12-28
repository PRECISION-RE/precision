use super::recompute_item_refusal::RecomputeItemRefusal;
use super::reply_storage::NativeReplyStorage;
use precision_claims::NamespaceId;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassBudget;

/// Pre-admitted response storage for one actual selected invocation.
#[derive(Debug, bon::Builder)]
pub(super) struct RecomputeItemReservation {
    pub namespace: NamespaceId,
    pub observed_revision: precision_journal::AnalysisRevision,
    pub success_contribution: Option<u64>,
    pub success_bytes: Option<u64>,
    pub failure_bytes: Option<u64>,
    #[builder(default)]
    pub completion_work: super::report_encoding_work::ReportEncodingWork,
    pub namespace_text: String,
    pub refusal: RecomputeItemRefusal,
}

impl RecomputeItemReservation {
    /// Prospective complete success framing recorded before publication.
    pub(super) fn measured_success_contribution(
        &self,
    ) -> Result<u64, super::error::NativeProjectionError> {
        self.success_contribution.ok_or(
            super::error::NativeProjectionError::SuccessMeasurementMissing {
                namespace: self.namespace,
            },
        )
    }

    /// Admits the next retained item and any replacement of its existing backing allocation.
    ///
    /// # Errors
    /// Original cumulative budget, checked capacity or actual allocation failure.
    pub(super) fn reserve_next(
        items: &mut Vec<Self>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        budget
            .charge_storage::<Self>(0)
            .map_err(NativeProducerError::from)?;
        NativeReplyStorage::reserve_next(items, items.len(), budget)
    }
}

#[cfg(test)]
mod tests {
    use super::super::admission::{NativeProjectionAdmission, NativeRefusalReservation};
    use super::super::test_support::bound;
    use super::*;
    use precision_binary_model::InputIdentity;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::cell::Cell;

    fn first_item(
        budget: &mut PassBudget<'_>,
    ) -> Result<Vec<RecomputeItemReservation>, OperationError> {
        let mut items = Vec::new();
        RecomputeItemReservation::reserve_next(&mut items, budget)?;
        let namespace = NamespaceId::new(InputIdentity::of_content(b"retained-item"));
        let namespace_text = NativeReplyStorage::namespace_text(namespace, budget)?;
        let refusal = NativeRefusalReservation::reserve(budget)?;
        items.push(
            RecomputeItemReservation::builder()
                .namespace(namespace)
                .observed_revision(super::super::test_support::result_revisions().0)
                .namespace_text(namespace_text)
                .refusal(RecomputeItemRefusal::Reserved(refusal))
                .build(),
        );
        Ok(items)
    }

    #[test]
    fn item_storage_stays_within_the_prepaid_slots_without_amortized_spare_capacity() {
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(64)
            .build();
        NativeProjectionAdmission::with_budget(&bounds, |budget| {
            let mut items = first_item(budget)?;
            assert_eq!(items.capacity(), items.len());
            for ordinal in 1_u64..6 {
                let allocation = allocation_counter::measure(|| {
                    RecomputeItemReservation::reserve_next(&mut items, budget).unwrap();
                });
                let namespace = NamespaceId::new(InputIdentity::of_content(&ordinal.to_le_bytes()));
                let namespace_text = NativeReplyStorage::namespace_text(namespace, budget)?;
                let refusal = NativeRefusalReservation::reserve(budget)?;
                items.push(
                    RecomputeItemReservation::builder()
                        .namespace(namespace)
                        .observed_revision(super::super::test_support::result_revisions().0)
                        .namespace_text(namespace_text)
                        .refusal(RecomputeItemRefusal::Reserved(refusal))
                        .build(),
                );
                eprintln!(
                    "item storage items={} capacity={} slot={} allocation_total={} peak={}",
                    items.len(),
                    items.capacity(),
                    size_of::<RecomputeItemReservation>(),
                    allocation.bytes_total,
                    allocation.bytes_max
                );
                assert_eq!(items.capacity(), items.len());
            }
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn replacement_backing_is_admitted_beside_the_original_item_before_growth() {
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(64)
            .build();
        let copied_bytes = Cell::new(0);
        let probe = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            let items = first_item(budget)?;
            copied_bytes.set(items.capacity() * size_of::<RecomputeItemReservation>());
            budget
                .charge_storage::<RecomputeItemReservation>(0)
                .map_err(NativeProducerError::from)?;
            budget
                .charge_payload(
                    crate::errors::NativeResponseMeasurementError::source_storage_bytes::<
                        super::super::error::NativeReplyStorageError,
                    >(),
                )
                .map_err(NativeProducerError::from)?;
            Err::<(), _>(
                NativeProducerError::from(budget.charge_payload(usize::MAX).unwrap_err()).into(),
            )
        })
        .unwrap_err();
        let ResourceBoundError::AccountingOverflow {
            current,
            additional,
            ..
        } = *bound(&probe)
        else {
            panic!("the native-width probe retains its actual accounting overflow");
        };
        assert_eq!(additional, u64::MAX);
        let required = current + copied_bytes.get() as u64;
        for limit in [required - 1, required] {
            let bounds = ResourceBounds::builder()
                .project_record_size_bytes(64)
                .pass_memory_bytes(limit)
                .build();
            let capacity = Cell::new(0);
            let completed = Cell::new(false);
            let result = NativeProjectionAdmission::with_budget(&bounds, |budget| {
                let mut items = first_item(budget)?;
                let result = RecomputeItemReservation::reserve_next(&mut items, budget);
                capacity.set(items.capacity());
                completed.set(result.is_ok());
                result
            });
            if limit < required {
                let error = result.unwrap_err();
                assert_eq!(
                    *bound(&error),
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit,
                        attempted: required,
                    }
                );
                assert_eq!(capacity.get(), 1);
                assert!(!completed.get());
            } else {
                result.unwrap();
                assert_eq!(capacity.get(), 2);
                assert!(completed.get());
            }
        }
    }
}
