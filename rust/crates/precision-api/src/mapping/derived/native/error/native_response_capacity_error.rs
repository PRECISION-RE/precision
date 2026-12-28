use precision_claims::NamespaceId;
use thiserror::Error;

/// Complete wire reservation refused before candidate effects.
#[derive(Debug, Error)]
#[error(
    "the native response reservation of {cumulative_bytes} bytes (singleton {singleton_bytes}, prefix {prefix_bytes}, terminal {terminal_bytes}) exceeds its {limit} byte capacity for namespace {namespace:?}"
)]
pub(in crate::mapping::derived::native) struct NativeResponseCapacityError {
    pub(in crate::mapping::derived::native) namespace: NamespaceId,
    pub(in crate::mapping::derived::native) limit: u64,
    pub(in crate::mapping::derived::native) server_limit: u64,
    pub(in crate::mapping::derived::native) client_limit: Option<u64>,
    pub(in crate::mapping::derived::native) prefix_bytes: u64,
    pub(in crate::mapping::derived::native) terminal_bytes: u64,
    pub(in crate::mapping::derived::native) singleton_bytes: u64,
    pub(in crate::mapping::derived::native) cumulative_bytes: u64,
    pub(in crate::mapping::derived::native) residual_bytes: u64,
    pub(in crate::mapping::derived::native) terminal_framed_bytes: u64,
}

impl From<NativeResponseCapacityError> for precision_operations::OperationError {
    fn from(cause: NativeResponseCapacityError) -> Self {
        precision_operations::NativeProducerError::from(
            crate::errors::NativeResponseMeasurementError::new(
                connectrpc::ErrorCode::ResourceExhausted,
                "native response capacity cannot admit the candidate",
                cause,
            ),
        )
        .into()
    }
}
