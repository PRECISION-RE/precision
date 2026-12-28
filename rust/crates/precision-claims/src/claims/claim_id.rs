use std::fmt;
use std::str::FromStr;

use precision_binary_model::InputIdentity;
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

use super::error::ClaimIdParseError;

/// Stable identifier of a claim: the SHA-256 of its content, written as 64 lowercase hexadecimal characters.
///
/// The same content gives the same identifier on every branch, which lets claims merge as sets.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct ClaimId(InputIdentity);

impl Serialize for ClaimId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl WireValue for ClaimId {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl ClaimId {
    /// Identifier with the given digest.
    #[must_use]
    pub const fn from_digest(digest: [u8; 32]) -> Self {
        Self(InputIdentity::from_digest(digest))
    }

    /// The digest.
    #[must_use]
    pub const fn digest(&self) -> &[u8; 32] {
        self.0.digest()
    }
}

impl fmt::Display for ClaimId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl fmt::Debug for ClaimId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ClaimId({self})")
    }
}

impl FromStr for ClaimId {
    type Err = ClaimIdParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self).map_err(ClaimIdParseError::new)
    }
}

impl TryFrom<String> for ClaimId {
    type Error = ClaimIdParseError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<ClaimId> for String {
    fn from(id: ClaimId) -> Self {
        id.to_string()
    }
}

impl precision_wire_model::SourceModel for ClaimId {
    type Error = precision_binary_model::InputIdentitySourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <precision_binary_model::InputIdentity as precision_wire_model::SourceModel>::classify_source_failure(source)
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <precision_binary_model::InputIdentity as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        crate::identity_source::project_identity(operation, source, visitor, |identity| {
            Self::from_digest(*identity.digest())
        })
    }
}

crate::identity_source::identity_constructions!(ClaimId, |identity| ClaimId::from_digest(
    *identity.digest()
));

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;

    use precision_wire_model::{WireNode, WireText, project};

    use super::ClaimId;

    #[test]
    fn the_hexadecimal_form_parses_back_to_the_same_identifier() {
        let id = ClaimId::from_digest([7; 32]);
        assert_eq!(id.to_string().parse::<ClaimId>(), Ok(id));
    }

    #[test]
    fn a_malformed_text_is_refused() {
        assert!("abcd".parse::<ClaimId>().is_err());
    }

    #[test]
    fn serialises_as_its_hexadecimal_string() {
        let id = ClaimId::from_digest([0; 32]);
        assert_eq!(
            serde_json::to_string(&id).unwrap(),
            format!("\"{}\"", "0".repeat(64))
        );
    }

    #[test]
    fn claim_identifier_view_uses_the_shared_complete_lowercase_identity_text() {
        let id = ClaimId::from_digest([0xab; 32]);
        let projected = project(&id, &mut |node| {
            let WireNode::Text(WireText::Characters(view)) = node else {
                panic!("claim identity is hexadecimal text")
            };
            let mut text = String::new();
            assert_eq!(
                view.visit_characters(&mut |character| {
                    text.push(character);
                    ControlFlow::Continue(())
                }),
                ControlFlow::Continue(())
            );
            assert_eq!(text, "ab".repeat(32));
            assert_eq!(view.utf8_len(), text.len());
            assert_eq!(
                serde_json::to_value(id).unwrap().as_str(),
                Some(text.as_str())
            );
            ControlFlow::Continue(())
        });
        assert!(matches!(
            projected,
            Ok(precision_wire_model::Projection::Completed)
        ));
    }
}
