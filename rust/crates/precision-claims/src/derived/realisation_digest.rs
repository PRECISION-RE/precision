use precision_binary_model::InputIdentity;
use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

/// Digest of the realisation that produced an examined namespace: artifact, provider versions and cache schemas.
///
/// It is history: a review keeps it to show what ran, and no identity, content digest or comparison reads it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel,
)]
#[serde(transparent)]
#[wire(view = RealisationDigestView)]
pub struct RealisationDigest(InputIdentity);

impl RealisationDigest {
    /// Digest of one realisation.
    #[must_use]
    pub const fn new(identity: InputIdentity) -> Self {
        Self(identity)
    }

    /// Digest of the realisation.
    #[must_use]
    pub const fn identity(self) -> InputIdentity {
        self.0
    }
}

impl precision_wire_model::SourceModel for RealisationDigest {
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
        crate::identity_source::project_identity(operation, source, visitor, Self::new)
    }
}

crate::identity_source::identity_constructions!(RealisationDigest, RealisationDigest::new);
