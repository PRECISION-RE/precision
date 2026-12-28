//! Integers of records: the decimal string form, the legacy reader and the JSON number bound.

#![forbid(unsafe_code)]

pub mod decimal_string;
mod decimal_string_error;
mod formatting;
pub mod legacy_integer;
mod safe_json_integer;
mod source;

pub use decimal_string_error::DecimalStringError;
pub use formatting::{DecimalText, with_decimal_text};
pub use safe_json_integer::{MAX_SAFE_JSON_INTEGER, MIN_SAFE_JSON_INTEGER};

pub use source::{DecimalSourceError, parse_decimal_text, parse_decimal_text_in};
