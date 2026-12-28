use super::constants::MAX_TYPE_DISPLAY_NAME_BYTES;
use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Text domain of a type display name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeNameKind {}
impl TextKind for TypeNameKind {
    const LABEL: &'static str = "type name";
    const MAX_BYTES: usize = MAX_TYPE_DISPLAY_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}
/// Type display name; names do not establish semantic identity.
pub type TypeName = BoundedText<TypeNameKind>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_allow_qualified_templates_and_reject_invalid_text() {
        let name = TypeName::new("std::vector<game::Node *>").unwrap();
        assert_eq!(
            serde_json::from_str::<TypeName>(&serde_json::to_string(&name).unwrap()).unwrap(),
            name
        );
        for text in [
            String::new(),
            "bad\nname".to_owned(),
            "a".repeat(MAX_TYPE_DISPLAY_NAME_BYTES + 1),
        ] {
            assert!(TypeName::new(text).is_err());
        }
    }
}
