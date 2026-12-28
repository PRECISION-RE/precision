use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Invalid compiled build-instance encoding.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
pub enum BuildInstanceParseError {
    /// The marker is not exactly one full transaction encoding.
    #[error(
        "build instance has {actual} bytes, expected {}",
        crate::constants::BUILD_INSTANCE_HEX_BYTES
    )]
    WrongLength {
        /// Actual text length.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        actual: usize,
    },
    /// Standard lowercase hexadecimal decoding failed.
    #[error("build instance encoding is refused")]
    Encoding(
        #[source]
        #[serde(with = "super::hexadecimal_error")]
        base16ct::Error,
    ),
}
