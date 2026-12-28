use precision_bounded_text::{BoundedText, TextKind, TextShape};

/// Text kind for a trusted complete implementation discriminator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtifactIdentityKind {}

impl TextKind for ArtifactIdentityKind {
    const LABEL: &'static str = "implementation artifact identity";
    const MAX_BYTES: usize = super::constants::MAX_IDENTITY_BYTES;
    const SHAPE: TextShape = TextShape::SingleLine;
}

/// Owner-attested identity of the executed implementation and its semantic dependencies.
///
/// Construction asserts complete build discrimination; text validation does not establish provenance.
/// A package version, pathname or source revision alone cannot satisfy this contract.
pub type ArtifactIdentity = BoundedText<ArtifactIdentityKind>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_identity_preserves_full_bounded_text_and_refuses_invalid_shapes() {
        let text = "trusted-full-executed-implementation-discriminator";
        assert_eq!(ArtifactIdentity::new(text).unwrap().as_str(), text);
        for text in ["", " padded", "two\nlines"] {
            assert!(ArtifactIdentity::new(text).is_err());
        }
        assert!(
            ArtifactIdentity::new("x".repeat(super::super::constants::MAX_IDENTITY_BYTES + 1))
                .is_err()
        );
    }
}
