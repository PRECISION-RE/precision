use precision_bounded_text::{BoundedText, TextKind, TextShape};

use super::attribution_field::AttributionField;
use super::constants::MAX_MODEL_NAME_BYTES;

/// Kind of bounded text held by the model field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModelKind {}

impl TextKind for ModelKind {
    const LABEL: &'static str = AttributionField::Model.name();
    const MAX_BYTES: usize = MAX_MODEL_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Exact model of an LLM as the client declared it; stored as declared, never verified.
pub type ModelName = BoundedText<ModelKind>;

#[cfg(test)]
mod tests {
    use precision_bounded_text::TextValueError;

    use super::{MAX_MODEL_NAME_BYTES, ModelName};

    #[test]
    fn a_model_name_over_the_limit_is_refused_naming_the_model_field() {
        let error = ModelName::new("m".repeat(MAX_MODEL_NAME_BYTES + 1)).unwrap_err();
        assert_eq!(
            error,
            TextValueError::TooLong {
                label: "model".into(),
                max_bytes: MAX_MODEL_NAME_BYTES,
                actual_bytes: MAX_MODEL_NAME_BYTES + 1,
            }
        );
    }

    #[test]
    fn a_model_name_at_the_limit_is_accepted() {
        assert!(ModelName::new("m".repeat(MAX_MODEL_NAME_BYTES)).is_ok());
    }
}
