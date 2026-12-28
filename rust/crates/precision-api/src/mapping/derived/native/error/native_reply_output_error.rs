use thiserror::Error;

/// Failure to prepare or consume the native reply's original prepaid output storage.
#[derive(Debug, Error)]
pub(in crate::mapping::derived::native) enum NativeReplyOutputError {
    #[error("native reply output of {bytes} bytes exceeds addressable storage")]
    LengthOverflow { bytes: u64 },
    #[error("native reply output of {bytes} bytes cannot be allocated")]
    Allocation {
        bytes: usize,
        #[source]
        source: std::collections::TryReserveError,
    },
    #[error("native reply output preparation lost its unique buffer")]
    BufferNotUnique,
}
