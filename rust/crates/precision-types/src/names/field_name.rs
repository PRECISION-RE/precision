use super::constants::MAX_TYPE_DISPLAY_NAME_BYTES;
use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Text domain of a record field display name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldNameKind {}
impl TextKind for FieldNameKind {
    const LABEL: &'static str = "field name";
    const MAX_BYTES: usize = MAX_TYPE_DISPLAY_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}
/// Named record member; an unnamed member has no name assertion.
pub type FieldName = BoundedText<FieldNameKind>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_names_are_checked_and_preserved() {
        let name = FieldName::new("next").unwrap();
        assert_eq!(
            serde_json::from_str::<FieldName>(&serde_json::to_string(&name).unwrap()).unwrap(),
            name
        );
        for text in [
            String::new(),
            "bad\0name".to_owned(),
            "a".repeat(MAX_TYPE_DISPLAY_NAME_BYTES + 1),
        ] {
            assert!(FieldName::new(text).is_err());
        }
    }
}
