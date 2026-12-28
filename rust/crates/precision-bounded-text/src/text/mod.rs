mod bounded_text;
mod decoded_text;
mod error;
mod text_kind;
mod text_shape;
mod validation;

pub use bounded_text::{BoundedText, BoundedTextCopyError};
pub use decoded_text::DecodedText;
pub use error::TextValueError;
pub use text_kind::TextKind;
pub use text_shape::TextShape;
pub use validation::{
    accepts_characters, accepts_decoded_text, accepts_plain_text,
    character_predicate_workspace_bytes, character_validation_workspace_bytes,
    plain_text_predicate_workspace_bytes, validate_byte_length, validate_characters,
    validate_decoded_text,
};

pub use error::BoundedTextSourceError;
