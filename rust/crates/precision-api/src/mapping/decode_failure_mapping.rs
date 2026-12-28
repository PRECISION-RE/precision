use precision_contract::precision::analysis::v1::DecodeFailure;
use precision_decoder::DecodeError;

/// Exact decoder refusal shared by analysis responses.
#[derive(Debug)]
pub(crate) struct DecodeFailureMapping;

impl DecodeFailureMapping {
    pub(crate) const fn of(error: DecodeError) -> DecodeFailure {
        match error {
            DecodeError::NoBytes => DecodeFailure::DECODE_FAILURE_NO_BYTES,
            DecodeError::Truncated => DecodeFailure::DECODE_FAILURE_TRUNCATED,
            DecodeError::Invalid => DecodeFailure::DECODE_FAILURE_INVALID,
            DecodeError::Encoding(_) => DecodeFailure::DECODE_FAILURE_ENCODING,
        }
    }
}
