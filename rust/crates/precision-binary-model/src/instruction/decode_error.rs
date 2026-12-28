use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::InstructionEncodingError;

/// Why a decoder gave no instruction.
///
/// Value capability only: the mixed external shape never gains object capability.
///
/// ```compile_fail,E0277
/// fn requires_object<T: precision_wire_model::WireObject>(_: &T) {}
/// requires_object(&precision_binary_model::DecodeError::NoBytes);
/// ```
///
/// Internal newtype flattening through this enum needs object capability and is refused.
///
/// ```compile_fail,E0277
/// #[derive(serde::Serialize, precision_wire_model_derive::WireModel)]
/// #[serde(tag = "kind")]
/// #[wire(view = FlattenedDecodeView)]
/// enum Flattened {
///     Decode(precision_binary_model::DecodeError),
/// }
/// ```
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Error, Serialize, Deserialize, WireModel, WireSource,
)]
#[wire(view = DecodeErrorView)]
#[wire_source(error = DecodeErrorSourceError, constructed, buffered_error = DecodeErrorBufferedSourceError)]
pub enum DecodeError {
    /// No byte was given.
    #[error("no byte to decode")]
    NoBytes,
    /// The bytes end inside an instruction.
    #[error("the bytes end inside an instruction")]
    Truncated,
    /// The bytes encode no instruction.
    #[error("the bytes encode no instruction")]
    Invalid,
    /// The bytes decode, but the provider's encoded-field coverage of them is inconsistent.
    #[error("the decoded instruction's encoded fields are inconsistent")]
    Encoding(#[source] InstructionEncodingError),
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use crate::ByteCount;

    use super::{DecodeError, InstructionEncodingError};

    #[test]
    fn an_encoding_cause_round_trips_and_stays_walkable() {
        let cause = InstructionEncodingError::Empty {
            offset: ByteCount::new(3),
        };
        let error = DecodeError::Encoding(cause);
        let text = serde_json::to_string(&error).unwrap();
        let read: DecodeError = serde_json::from_str(&text).unwrap();
        assert_eq!(read, error);
        assert!(read.source().unwrap().is::<InstructionEncodingError>());
    }
}
