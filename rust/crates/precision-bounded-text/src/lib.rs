//! Text values validated once at construction: bounded in length, free of control characters.

#![forbid(unsafe_code)]

mod text;

pub use text::{
    BoundedText, BoundedTextCopyError, DecodedText, TextKind, TextShape, TextValueError,
    accepts_characters, accepts_decoded_text, accepts_plain_text,
    character_predicate_workspace_bytes, character_validation_workspace_bytes,
    plain_text_predicate_workspace_bytes, validate_byte_length, validate_characters,
    validate_decoded_text,
};

pub use text::BoundedTextSourceError;
