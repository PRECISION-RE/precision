use super::constants::MAX_TYPE_IDENTITY_TEXT_BYTES;
use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Text domain of an explicit source scope for type identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeNamespaceKind {}
impl TextKind for TypeNamespaceKind {
    const LABEL: &'static str = "type namespace";
    const MAX_BYTES: usize = MAX_TYPE_IDENTITY_TEXT_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Source identity and scope, independent of binary addresses and type display names.
pub type TypeNamespace = BoundedText<TypeNamespaceKind>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn namespaces_are_nonempty_single_line_and_bounded() {
        for text in [
            "pdb:guid:age/module",
            "project:user/types",
            "library:vendor:version",
        ] {
            let namespace = TypeNamespace::new(text).unwrap();
            assert_eq!(namespace.as_str(), text);
        }
        for text in [
            String::new(),
            "two\nlines".to_owned(),
            "a".repeat(MAX_TYPE_IDENTITY_TEXT_BYTES + 1),
        ] {
            assert!(TypeNamespace::new(text).is_err());
        }
    }
}
