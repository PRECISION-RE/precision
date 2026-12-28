use thiserror::Error;

/// Checked backing storage for native replies under their original budget.
#[derive(Debug, Error)]
pub(in crate::mapping::derived::native) enum NativeReplyStorageError {
    #[error("native reply item count {count} cannot add another slot")]
    SlotCountOverflow { count: usize },
    #[error("native reply backing for {slots} slots cannot use {item_bytes} bytes per item")]
    ByteCountOverflow { slots: usize, item_bytes: usize },
    #[error("native reply backing for {slots} slots cannot be allocated")]
    Allocation {
        slots: usize,
        #[source]
        source: std::collections::TryReserveError,
    },
    #[error("native reply namespace text cannot be allocated")]
    NamespaceAllocation(#[source] std::collections::TryReserveError),
}

impl From<NativeReplyStorageError> for precision_operations::NativeProducerError {
    fn from(cause: NativeReplyStorageError) -> Self {
        Self::from(crate::errors::NativeResponseMeasurementError::new(
            connectrpc::ErrorCode::ResourceExhausted,
            "native reply storage cannot be admitted",
            cause,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::NativeResponseMeasurementError;
    use connectrpc::ErrorCode;
    use precision_operations::{NativeProducerError, OperationError};
    use std::error::Error;

    #[test]
    fn storage_refusals_keep_their_original_typed_cause_and_public_resource_code() {
        let allocation = || Vec::<u8>::new().try_reserve(usize::MAX).unwrap_err();
        for cause in [
            NativeReplyStorageError::SlotCountOverflow { count: usize::MAX },
            NativeReplyStorageError::ByteCountOverflow {
                slots: usize::MAX,
                item_bytes: 2,
            },
            NativeReplyStorageError::Allocation {
                slots: usize::MAX,
                source: allocation(),
            },
            NativeReplyStorageError::NamespaceAllocation(allocation()),
        ] {
            let original = std::mem::discriminant(&cause);
            let mut retained_operation = None;
            let allocation = allocation_counter::measure(|| {
                retained_operation = Some(OperationError::from(NativeProducerError::from(cause)));
            });
            assert_eq!(allocation.count_total, 2);
            assert_eq!(
                allocation.bytes_total,
                (size_of::<NativeReplyStorageError>() + size_of::<NativeResponseMeasurementError>())
                    as u64
            );
            assert_eq!(allocation.bytes_max, allocation.bytes_total);
            let operation = retained_operation.unwrap();
            assert_eq!(
                crate::ErrorCodes::code(&operation),
                ErrorCode::ResourceExhausted
            );
            let OperationError::NativeProducer(NativeProducerError::ResponseMeasurement(cause)) =
                operation
            else {
                panic!("storage admission retains its response-measurement owner");
            };
            let measurement = cause
                .downcast_ref::<NativeResponseMeasurementError>()
                .unwrap();
            assert_eq!(measurement.code(), ErrorCode::ResourceExhausted);
            let retained = measurement
                .source()
                .unwrap()
                .downcast_ref::<NativeReplyStorageError>()
                .unwrap();
            assert_eq!(std::mem::discriminant(retained), original);
            match retained {
                NativeReplyStorageError::SlotCountOverflow { count } => {
                    assert_eq!(*count, usize::MAX);
                }
                NativeReplyStorageError::ByteCountOverflow { slots, item_bytes } => {
                    assert_eq!((*slots, *item_bytes), (usize::MAX, 2));
                }
                NativeReplyStorageError::Allocation { slots, source } => {
                    assert_eq!(*slots, usize::MAX);
                    assert!(
                        retained
                            .source()
                            .unwrap()
                            .downcast_ref::<std::collections::TryReserveError>()
                            .is_some()
                    );
                    assert!(source.source().is_none());
                }
                NativeReplyStorageError::NamespaceAllocation(source) => {
                    assert!(
                        retained
                            .source()
                            .unwrap()
                            .downcast_ref::<std::collections::TryReserveError>()
                            .is_some()
                    );
                    assert!(source.source().is_none());
                }
            }
        }
    }
}
