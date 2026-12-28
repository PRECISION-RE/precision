use thiserror::Error;

/// Checked generated-message traversal accounting failure.
#[derive(Debug, Error)]
pub(in crate::mapping::derived::native) enum NativeEncodingWorkError {
    #[error(transparent)]
    Stopped(#[from] precision_pass_host::PassStop),
    #[error("protobuf size-cache slot after {current} messages exceeds its counter")]
    MessageSlots { current: usize },
    #[error("JSON scalar storage {current} plus {additional} bytes exceeds its counter")]
    ScalarBytes { current: usize, additional: usize },
    #[error("JSON scalar count {current} plus {additional} values exceeds its counter")]
    ScalarValues { current: usize, additional: usize },
    #[error("protobuf cache storage for {slots} message slots exceeds its byte counter")]
    CacheBytes { slots: usize },
    #[error("protobuf cache for {slots} message slots cannot be allocated")]
    CacheAllocation {
        slots: usize,
        #[source]
        source: std::collections::TryReserveError,
    },
}
