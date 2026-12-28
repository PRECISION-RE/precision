use precision_binary_model::InputIdentity;
use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

/// Stored-byte address of one namespace evidence record.
///
/// It serves storage and integrity only: it names the bytes as written, so one content written by two codecs has
/// two addresses and one content digest.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, WireModel,
)]
#[serde(transparent)]
#[wire(view = EvidenceAddressView)]
pub struct EvidenceAddress(InputIdentity);

impl EvidenceAddress {
    /// Address of the stored bytes of one evidence record.
    #[must_use]
    pub const fn new(identity: InputIdentity) -> Self {
        Self(identity)
    }

    /// Digest of the stored bytes.
    #[must_use]
    pub const fn identity(self) -> InputIdentity {
        self.0
    }
}

impl std::fmt::Display for EvidenceAddress {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl precision_wire_model::SourceModel for EvidenceAddress {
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

crate::identity_source::identity_constructions!(EvidenceAddress, EvidenceAddress::new);
