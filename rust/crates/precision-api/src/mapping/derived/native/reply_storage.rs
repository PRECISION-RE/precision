use super::error::NativeReplyStorageError;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassBudget;

/// Replacement backing beside already admitted native reply slots.
pub(super) struct NativeReplyStorage;

impl NativeReplyStorage {
    const NAMESPACE_BUFFERS: usize = 2;

    /// Owned namespace text and its scoped hexadecimal buffer before execution.
    ///
    /// # Errors
    /// Original cumulative budget or actual text allocation failure.
    pub(super) fn namespace_text(
        namespace: precision_claims::NamespaceId,
        budget: &mut PassBudget<'_>,
    ) -> Result<String, OperationError> {
        let mut text = Self::namespace_buffer(budget)?;
        namespace
            .identity()
            .with_hexadecimal_text(|identity| text.push_str(identity));
        Ok(text)
    }

    /// Namespace backing reserved before the selected namespace is known.
    pub(super) fn namespace_buffer(budget: &mut PassBudget<'_>) -> Result<String, OperationError> {
        budget
            .charge_payload(
                precision_binary_model::SHA256_HEX_CHARS * Self::NAMESPACE_BUFFERS
                    + crate::errors::NativeResponseMeasurementError::source_storage_bytes::<
                        NativeReplyStorageError,
                    >(),
            )
            .map_err(NativeProducerError::from)?;
        let mut text = String::new();
        text.try_reserve_exact(precision_binary_model::SHA256_HEX_CHARS)
            .map_err(NativeReplyStorageError::NamespaceAllocation)
            .map_err(NativeProducerError::from)?;
        Ok(text)
    }

    /// Reserves the next logical slot after its own storage admission.
    ///
    /// # Errors
    /// Original cumulative budget, checked capacity or actual allocation failure.
    pub(super) fn reserve_next<T>(
        values: &mut Vec<T>,
        occupied: usize,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        budget
            .charge_payload(
                crate::errors::NativeResponseMeasurementError::source_storage_bytes::<
                    NativeReplyStorageError,
                >(),
            )
            .map_err(NativeProducerError::from)?;
        let required = occupied.checked_add(1).ok_or_else(|| {
            NativeProducerError::from(NativeReplyStorageError::SlotCountOverflow {
                count: occupied,
            })
        })?;
        if required > values.capacity() {
            let copied_bytes = occupied.checked_mul(size_of::<T>()).ok_or_else(|| {
                NativeProducerError::from(NativeReplyStorageError::ByteCountOverflow {
                    slots: occupied,
                    item_bytes: size_of::<T>(),
                })
            })?;
            budget
                .charge_payload(copied_bytes)
                .map_err(NativeProducerError::from)?;
            values
                .try_reserve_exact(required - values.len())
                .map_err(|source| {
                    NativeProducerError::from(NativeReplyStorageError::Allocation {
                        slots: required,
                        source,
                    })
                })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::admission::NativeProjectionAdmission;
    use super::super::test_support::bound;
    use super::*;
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::cell::Cell;

    #[test]
    fn namespace_text_has_one_exact_allocation_and_survives_the_source_scope() {
        let namespace = NamespaceId::new(InputIdentity::of_content(b"prepaid namespace text"));
        let expected = namespace.identity().to_string();
        let bounds = ResourceBounds::default();
        let mut actual = None;
        NativeProjectionAdmission::with_budget(&bounds, |budget| {
            budget
                .charge_payload(32)
                .map_err(NativeProducerError::from)?;
            let allocation = allocation_counter::measure(|| {
                actual = Some(NativeReplyStorage::namespace_text(namespace, budget).unwrap());
            });
            assert_eq!(allocation.count_total, 1);
            assert_eq!(
                allocation.bytes_total,
                precision_binary_model::SHA256_HEX_CHARS as u64
            );
            Ok(())
        })
        .unwrap();
        let text = actual.unwrap();
        assert_eq!(text, expected);
        assert_eq!(text.capacity(), precision_binary_model::SHA256_HEX_CHARS);
    }

    #[test]
    fn original_sibling_refuses_namespace_buffers_before_producing_text() {
        let namespace = NamespaceId::new(InputIdentity::of_content(b"bounded namespace text"));
        let required = 32
            + precision_binary_model::SHA256_HEX_CHARS
            + size_of::<[u8; precision_binary_model::SHA256_HEX_CHARS]>()
            + crate::errors::NativeResponseMeasurementError::source_storage_bytes::<
                NativeReplyStorageError,
            >();
        let reached = Cell::new(false);
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes((required - 1) as u64)
            .build();
        let error = NativeProjectionAdmission::with_budget(&bounds, |budget| {
            budget
                .charge_payload(32)
                .map_err(NativeProducerError::from)?;
            let text = NativeReplyStorage::namespace_text(namespace, budget)?;
            reached.set(true);
            Ok(text)
        })
        .unwrap_err();
        assert_eq!(
            *bound(&error),
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: (required - 1) as u64,
                attempted: required as u64,
            }
        );
        assert!(!reached.get());
    }
}
