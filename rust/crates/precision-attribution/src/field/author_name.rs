use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::attribution_field::AttributionField;
use super::constants::MAX_AUTHOR_NAME_BYTES;

/// Kind of bounded text held by the author field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthorKind {}

impl TextKind for AuthorKind {
    const LABEL: &'static str = AttributionField::Author.name();
    const MAX_BYTES: usize = MAX_AUTHOR_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// User name of the author of a change.
pub type AuthorName = BoundedText<AuthorKind>;

#[cfg(test)]
mod tests {
    use precision_bounded_text::TextValueError;

    use super::{AuthorName, MAX_AUTHOR_NAME_BYTES};

    #[test]
    fn an_author_name_over_the_limit_is_refused_naming_the_author_field() {
        let error = AuthorName::new("a".repeat(MAX_AUTHOR_NAME_BYTES + 1)).unwrap_err();
        assert_eq!(
            error,
            TextValueError::TooLong {
                label: "author".into(),
                max_bytes: MAX_AUTHOR_NAME_BYTES,
                actual_bytes: MAX_AUTHOR_NAME_BYTES + 1,
            }
        );
    }

    #[test]
    fn an_author_name_at_the_limit_is_accepted() {
        assert!(AuthorName::new("a".repeat(MAX_AUTHOR_NAME_BYTES)).is_ok());
    }
}
