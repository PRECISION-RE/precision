use super::constants::MAX_TYPE_IDENTITY_TEXT_BYTES;
use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Text domain of a source-local stable type key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeKeyKind {}
impl TextKind for TypeKeyKind {
    const LABEL: &'static str = "type key";
    const MAX_BYTES: usize = MAX_TYPE_IDENTITY_TEXT_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Source-local type key; a name alone does not establish type identity.
pub type TypeKey = BoundedText<TypeKeyKind>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_are_checked_without_imposing_a_source_format() {
        for text in ["0x1000", "unit/type/42", "user-defined-key"] {
            let key = TypeKey::new(text).unwrap();
            assert_eq!(
                serde_json::from_str::<TypeKey>(&serde_json::to_string(&key).unwrap()).unwrap(),
                key
            );
        }
        for text in [
            String::new(),
            "bad\0key".to_owned(),
            "a".repeat(MAX_TYPE_IDENTITY_TEXT_BYTES + 1),
        ] {
            assert!(TypeKey::new(text).is_err());
        }
    }
}
