use connectrpc::ErrorCode;
use std::error::Error;
use thiserror::Error;

/// Static public response diagnostic with its original concrete source.
#[derive(Debug, Error)]
#[error("{}: {message}", .code.as_str())]
pub(crate) struct NativeResponseMeasurementError {
    code: ErrorCode,
    message: &'static str,
    #[source]
    source: Box<dyn Error + Send + Sync>,
}

impl NativeResponseMeasurementError {
    /// Diagnostic with one retained concrete source allocation.
    pub(crate) fn new<T: Error + Send + Sync + 'static>(
        code: ErrorCode,
        message: &'static str,
        source: T,
    ) -> Self {
        Self {
            code,
            message,
            source: Box::new(source),
        }
    }

    /// Public code attached to this exact diagnostic.
    pub(crate) const fn code(&self) -> ErrorCode {
        self.code
    }

    /// Requested heap bytes of the source body and its retained wrapper.
    pub(crate) const fn source_storage_bytes<T>() -> usize {
        size_of::<T>() + size_of::<Self>()
    }
}

impl From<NativeResponseMeasurementError> for precision_operations::NativeProducerError {
    fn from(source: NativeResponseMeasurementError) -> Self {
        Self::ResponseMeasurement(Box::new(source))
    }
}
