use super::{TypeKey, TypeNamespace, constants::TYPE_ID_DOMAIN, error::TypeIdParseError};
use precision_binary_model::InputIdentity;
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fmt, str::FromStr};

/// Stable identity of one source-scoped type, independent of its evolving definition.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct TypeId(InputIdentity);

impl Serialize for TypeId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl WireValue for TypeId {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl TypeId {
    /// Visits the canonical lowercase digest text within its fixed scalar buffer.
    pub fn with_hexadecimal_text<R>(&self, visitor: impl FnOnce(&str) -> R) -> R {
        self.0.with_hexadecimal_text(visitor)
    }

    /// Identity with the supplied domain-separated digest.
    #[must_use]
    pub const fn from_digest(digest: [u8; super::TYPE_ID_DIGEST_BYTES]) -> Self {
        Self(InputIdentity::from_digest(digest))
    }

    /// Identity from an explicit namespace and its source-local key.
    #[must_use]
    pub fn from_source(namespace: &TypeNamespace, key: &TypeKey) -> Self {
        let mut hasher = Sha256::new();
        for text in [TYPE_ID_DOMAIN, namespace.as_str(), key.as_str()] {
            hasher.update((text.len() as u64).to_be_bytes());
            hasher.update(text.as_bytes());
        }
        Self(InputIdentity::from_digest(hasher.finalize().into()))
    }

    /// Domain-separated identity digest.
    #[must_use]
    pub const fn digest(&self) -> &[u8] {
        self.0.digest()
    }
}
impl fmt::Display for TypeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}
impl fmt::Debug for TypeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "TypeId({self})")
    }
}
impl FromStr for TypeId {
    type Err = TypeIdParseError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self).map_err(TypeIdParseError::new)
    }
}
impl TryFrom<String> for TypeId {
    type Error = TypeIdParseError;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}
impl From<TypeId> for String {
    fn from(identity: TypeId) -> Self {
        identity.to_string()
    }
}

impl precision_wire_model::SourceConstruction for TypeId {
    type Value = Self;

    fn construct_direct(
        operation: &::precision_wire_model::ModelOperation<
            '_,
            '_,
            '_,
            precision_binary_model::InputIdentitySourceError,
        >,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, precision_binary_model::InputIdentitySourceError>
    {
        Ok(
            <InputIdentity as precision_wire_model::SourceConstruction>::construct_direct(
                operation, source,
            )?
            .map_continue(Self),
        )
    }
}

impl precision_wire_model::SourceModel for TypeId {
    type Error = precision_binary_model::InputIdentitySourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <InputIdentity as precision_wire_model::SourceModel>::classify_source_failure(source)
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <InputIdentity as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        let std::ops::ControlFlow::Continue(value) =
            <Self as precision_wire_model::SourceConstruction>::construct_direct(
                operation, source,
            )?
        else {
            return Ok(precision_wire_model::Projection::Stopped);
        };
        let outcome = visitor(&value);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(precision_wire_model::Projection::Stopped);
        }
        Ok(outcome.into())
    }
}

impl precision_wire_model::BufferedSourceConstruction for TypeId {
    type Value = Self;

    fn construct_buffered(
        operation: &::precision_wire_model::ModelOperation<
            '_,
            '_,
            '_,
            precision_binary_model::InputIdentitySourceError,
        >,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, precision_binary_model::InputIdentitySourceError>
    {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            operation,
            source.node(),
        )
    }
}

impl precision_wire_model::BufferedSourceModel for TypeId {
    type Error = precision_binary_model::InputIdentitySourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as precision_wire_model::SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <Self as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        <Self as precision_wire_model::SourceModel>::with_source(operation, source.node(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_identity_inspection_preserves_shape_rejection() {
        use precision_wire_model::{
            ModelOperation, SourceConstruction, SourceContext, SourceFailureClass, SourceModel,
            SourceNode,
        };

        let context = SourceContext::refusing();
        let error =
            TypeId::construct_direct(&ModelOperation::raw(&context), SourceNode::Null).unwrap_err();
        assert_eq!(
            TypeId::classify_source_failure(&error),
            SourceFailureClass::SemanticRejection
        );
    }

    #[test]
    fn prior_typed_stop_precedes_type_identity_shape() {
        use precision_wire_model::{ModelOperation, SourceConstruction, SourceContext, SourceNode};
        use std::ops::ControlFlow;

        let context = SourceContext::refusing();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                TypeId::construct_direct(&ModelOperation::raw(&context), SourceNode::Null),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn scoped_digest_text_matches_the_established_identity_spelling() {
        for digest in [[0; 32], [1; 32], [127; 32], [128; 32], [255; 32]] {
            let identity = TypeId::from_digest(digest);
            let expected = identity.to_string();
            for _ in 0..2 {
                identity.with_hexadecimal_text(|text| {
                    assert_eq!(text, expected);
                    assert_eq!(text.parse::<TypeId>(), Ok(identity));
                });
            }
        }
    }

    fn id(namespace: &str, key: &str) -> TypeId {
        TypeId::from_source(
            &TypeNamespace::new(namespace).unwrap(),
            &TypeKey::new(key).unwrap(),
        )
    }
    #[test]
    fn identity_is_framed_scoped_and_independent_of_display_names() {
        assert_ne!(id("ab", "c"), id("a", "bc"));
        assert_ne!(id("library:A", "Node"), id("library:B", "Node"));
        assert_ne!(id("library:A", "1"), id("library:A", "2"));
        let identity = id("project:user", "Node");
        assert_eq!(
            identity.to_string(),
            "be48827375c751fc9b114dd76b702b8e34c0be0bcde6522344c208a3a312d32a"
        );
        assert_eq!(identity.digest().len(), 32);
        assert_eq!(identity.to_string().parse::<TypeId>().unwrap(), identity);
        assert_eq!(
            serde_json::from_str::<TypeId>(&serde_json::to_string(&identity).unwrap()).unwrap(),
            identity
        );
        for invalid in [
            "ABC".to_owned(),
            identity.to_string().to_uppercase(),
            "g".repeat(64),
        ] {
            assert!(invalid.parse::<TypeId>().is_err());
        }
    }
    #[test]
    fn a_persisted_digest_keeps_its_exact_identity() {
        let digest = [7; super::super::TYPE_ID_DIGEST_BYTES];
        let identity = TypeId::from_digest(digest);
        assert_eq!(identity.digest(), digest);
        assert_eq!(identity.to_string(), "07".repeat(32));
    }
}
