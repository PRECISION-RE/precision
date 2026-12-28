use super::constants::MAX_CALLING_CONVENTION_NAME_BYTES;
use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Text kind of an extensible calling-convention label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallingConventionNameKind {}

impl TextKind for CallingConventionNameKind {
    const LABEL: &'static str = "calling convention name";
    const MAX_BYTES: usize = MAX_CALLING_CONVENTION_NAME_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Bounded convention label; actual storage is described independently.
pub type CallingConventionName = BoundedText<CallingConventionNameKind>;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_labels_remain_extensible_and_validated() {
        for text in ["__fastcall", "__thiscall", "msvc.__aulldvrm.registers"] {
            let name = CallingConventionName::new(text).unwrap();
            assert_eq!(name.as_str(), text);
            assert_eq!(
                serde_json::from_str::<CallingConventionName>(
                    &serde_json::to_string(&name).unwrap()
                )
                .unwrap(),
                name
            );
        }
        for text in [
            String::new(),
            "two
lines"
                .to_owned(),
            "a".repeat(MAX_CALLING_CONVENTION_NAME_BYTES + 1),
        ] {
            assert!(CallingConventionName::new(text).is_err());
        }
    }
}
