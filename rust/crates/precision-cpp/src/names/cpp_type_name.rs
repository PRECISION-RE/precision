use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::constants::MAX_CPP_TYPE_NAME_BYTES;

/// Bounded single-line C++ type name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CppTypeNameKind {}

impl TextKind for CppTypeNameKind {
    const LABEL: &'static str = "C++ type name";
    const MAX_BYTES: usize = MAX_CPP_TYPE_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Decorated or rendered C++ type name validated at construction.
pub type CppTypeName = BoundedText<CppTypeNameKind>;

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "bounded type-name assertions")]
mod tests {
    use super::*;
    use precision_bounded_text::TextValueError;

    #[test]
    fn type_names_enforce_the_same_bounds_at_construction_and_deserialization() {
        for text in ["", " padded", "line\nbreak"] {
            assert!(CppTypeName::new(text).is_err());
            let encoded = serde_json::to_string(text).unwrap();
            assert!(serde_json::from_str::<CppTypeName>(&encoded).is_err());
        }
        let longest = "A".repeat(MAX_CPP_TYPE_NAME_BYTES);
        let name = CppTypeName::new(&longest).unwrap();
        let encoded = serde_json::to_string(&name).unwrap();
        assert_eq!(serde_json::from_str::<CppTypeName>(&encoded).unwrap(), name);
        assert!(matches!(
            CppTypeName::new(format!("{longest}A")),
            Err(TextValueError::TooLong { .. })
        ));
    }
}
