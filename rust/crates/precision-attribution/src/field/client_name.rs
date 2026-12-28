use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::attribution_field::AttributionField;
use super::constants::MAX_CLIENT_NAME_BYTES;

/// Kind of bounded text held by the client field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClientKind {}

impl TextKind for ClientKind {
    const LABEL: &'static str = AttributionField::Client.name();
    const MAX_BYTES: usize = MAX_CLIENT_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Name of the surface that made a change, such as `cli`, `mcp` or `gui`.
pub type ClientName = BoundedText<ClientKind>;

#[cfg(test)]
mod tests {
    use precision_bounded_text::TextValueError;

    use super::{ClientName, MAX_CLIENT_NAME_BYTES};

    #[test]
    fn a_client_name_over_the_limit_is_refused_naming_the_client_field() {
        let error = ClientName::new("c".repeat(MAX_CLIENT_NAME_BYTES + 1)).unwrap_err();
        assert_eq!(
            error,
            TextValueError::TooLong {
                label: "client".into(),
                max_bytes: MAX_CLIENT_NAME_BYTES,
                actual_bytes: MAX_CLIENT_NAME_BYTES + 1,
            }
        );
    }

    #[test]
    fn a_client_name_at_the_limit_is_accepted() {
        assert!(ClientName::new("c".repeat(MAX_CLIENT_NAME_BYTES)).is_ok());
    }
}
