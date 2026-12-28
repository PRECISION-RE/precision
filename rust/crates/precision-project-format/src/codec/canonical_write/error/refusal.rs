use std::fmt::Display;

use thiserror::Error;

use crate::codec::RecordError;

/// A [`RecordError`] as the error type of the serializers that write a record.
#[derive(Debug, Error)]
#[error(transparent)]
pub(in crate::codec::canonical_write) struct Refusal(#[from] RecordError);

impl Refusal {
    /// The refusal of the record.
    pub(in crate::codec::canonical_write) fn into_record_error(self) -> RecordError {
        self.0
    }
}

impl serde::ser::Error for Refusal {
    fn custom<T: Display>(message: T) -> Self {
        Self(RecordError::Capture(serde_content::Error::custom(message)))
    }
}
