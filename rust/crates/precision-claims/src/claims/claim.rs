use std::ops::ControlFlow;

use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

use super::claim_content::ClaimContent;
use super::claim_id::ClaimId;
use super::claim_status::ClaimStatus;
use super::claim_wire::{ClaimWire, ClaimWireSourceError};
use super::error::ClaimError;

/// One assertion by one producer about one element: its content, the identifier the content derives and its status.
///
/// A claim is never removed by arbitration; only its producer retracts it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "ClaimWire")]
pub struct Claim {
    wire: ClaimWire,
}

impl Serialize for Claim {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.wire.serialize(serializer)
    }
}

impl WireValue for Claim {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.wire, visitor)
    }
}

#[bon::bon]
impl Claim {
    /// Active claim with `content`.
    #[must_use]
    pub fn new(content: ClaimContent) -> Self {
        Self {
            wire: ClaimWire {
                id: content.id(),
                content,
                status: ClaimStatus::Active,
            },
        }
    }

    /// Claim read back from storage with the identifier and the status it was stored with.
    ///
    /// # Errors
    ///
    /// [`ClaimError::IdMismatch`] when `id` is not the identifier `content` derives.
    #[builder(finish_fn = build)]
    pub fn from_stored(
        id: ClaimId,
        content: ClaimContent,
        status: ClaimStatus,
    ) -> Result<Self, ClaimError> {
        let derived = content.id();
        super::claim_validation::validate_claim_identity(id, derived)?;
        Ok(Self {
            wire: ClaimWire {
                id,
                content,
                status,
            },
        })
    }

    /// The claim after its producer retracted it.
    #[must_use]
    pub fn retracted(self) -> Self {
        self.with_status(ClaimStatus::Retracted)
    }

    /// The same claim with another status; the identifier does not depend on the status.
    #[must_use]
    pub fn with_status(self, status: ClaimStatus) -> Self {
        Self {
            wire: ClaimWire {
                status,
                ..self.wire
            },
        }
    }

    /// Identifier of the claim.
    #[must_use]
    pub const fn id(&self) -> ClaimId {
        self.wire.id
    }

    /// Content of the claim.
    #[must_use]
    pub const fn content(&self) -> &ClaimContent {
        &self.wire.content
    }

    /// Whether the producer still stands behind the claim.
    #[must_use]
    pub const fn status(&self) -> ClaimStatus {
        self.wire.status
    }

    /// Supplies fixed source facts only after the complete declaration and typed identifier validate.
    /// The original source account remains live through the facts and wire consumer.
    ///
    /// # Errors
    /// Original source, model, resource, projection or consumer refusal.
    ///
    /// ```compile_fail,E0521
    /// use std::{convert::Infallible, ops::ControlFlow};
    /// use precision_claims::Claim;
    /// use precision_wire_model::{SourceContext, SourceNode};
    /// let context = SourceContext::refusing();
    /// let mut escaped = None;
    /// let _ = Claim::project_source_facts::<Infallible>(&context, SourceNode::Null, &mut |facts, _| {
    ///     escaped = Some(facts);
    ///     Ok(ControlFlow::Continue(()))
    /// });
    /// ```
    pub fn project_source_facts<VisitorError: std::error::Error + 'static>(
        context: &precision_wire_model::SourceContext<'_>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut super::ClaimSourceFactsVisitor<'_, VisitorError>,
    ) -> Result<precision_wire_model::Projection, super::ClaimSourceFactsError<VisitorError>> {
        super::source::with_claim_facts(context, source, visitor)
    }

    /// Validates a stable stored source with no claim view to deliver.
    ///
    /// The source must replay the same stored data throughout the call.
    ///
    /// # Errors
    /// Original declaration, identity, admission or source protocol refusal.
    pub fn validate_stored_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimSourceError>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<precision_wire_model::Projection, ClaimSourceError> {
        super::source::validate_stored_claim_source(operation, source)
    }

    /// Checks the identifier after all claim fields have validated.
    ///
    /// The content source must be the same immutable member that supplied the identity inputs.
    ///
    /// # Errors
    /// Original identifier, source, admission or model protocol refusal.
    #[doc(hidden)]
    pub fn validate_stored_identity(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimSourceError>,
        content: precision_wire_model::SourceNode<'_>,
        declared: ClaimId,
        inputs: &crate::StoredClaimIdentityInputs,
    ) -> Result<precision_wire_model::Projection, ClaimSourceError> {
        Self::validate_stored_identity_with_native_value(operation, content, declared, inputs, None)
    }

    /// Checks the identifier using the same proven native value as the semantic validation.
    ///
    /// The content, identity inputs and proof must come from the same immutable declaration.
    ///
    /// # Errors
    /// Original identifier, source, admission or model protocol refusal.
    #[doc(hidden)]
    pub fn validate_stored_identity_with_native_value(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimSourceError>,
        content: precision_wire_model::SourceNode<'_>,
        declared: ClaimId,
        inputs: &crate::StoredClaimIdentityInputs,
        native: Option<&crate::StoredNativeValue<'_>>,
    ) -> Result<precision_wire_model::Projection, ClaimSourceError> {
        super::source::validate_stored_claim_identity(operation, content, declared, inputs, native)
    }

    /// Checks an identifier using the native assertion and the text of the same proved declaration.
    ///
    /// All supplied values must belong to the original immutable source and source account.
    ///
    /// # Errors
    /// Original identifier, checkpoint, or source admission refusal.
    #[doc(hidden)]
    pub fn validate_proved_native_identity(
        context: &precision_wire_model::SourceContext<'_>,
        declared: ClaimId,
        inputs: &crate::StoredClaimIdentityInputs,
        native: &crate::StoredNativeValue<'_>,
        text: &dyn crate::StoredClaimIdentityText<'_>,
        shares_live_admission: bool,
    ) -> Result<ControlFlow<()>, ClaimSourceError> {
        let ControlFlow::Continue(derived) =
            inputs.derive_proved_native(context, native, text, shares_live_admission)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        super::claim_validation::validate_claim_identity(declared, derived)?;
        Ok(ControlFlow::Continue(()))
    }

    /// Fully admitted caller workspace for the already proved native identity.
    #[doc(hidden)]
    #[must_use]
    pub fn proved_native_identity_workspace(
        native: &crate::StoredNativeValue<'_>,
        text_scan: usize,
        shares_live_admission: bool,
    ) -> usize {
        super::source::proved_native_identity_workspace(
            Some(native),
            text_scan,
            shares_live_admission,
        )
    }

    /// Validates a plain native identity inside the original inert source grant.
    ///
    /// The caller has proved that the native value and text share this source,
    /// and that its local source checkpoint has no provider side effects.
    ///
    /// # Errors
    /// Original identity or source checkpoint refusal.
    #[doc(hidden)]
    pub fn validate_proved_plain_native_identity(
        declared: &ClaimId,
        inputs: &crate::StoredClaimIdentityInputs,
        native: &crate::StoredNativeValue<'_>,
        text: &dyn crate::StoredClaimIdentityText<'_>,
        check: impl Fn(
            Option<precision_wire_model::SourcePosition>,
        ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError>,
    ) -> Result<ControlFlow<()>, ClaimSourceError> {
        let derived = super::source::identity_from_plain_native(inputs, native, text, check)?;
        let ControlFlow::Continue(derived) = derived else {
            return Ok(ControlFlow::Break(()));
        };
        super::claim_validation::validate_claim_identity(*declared, derived)?;
        Ok(ControlFlow::Continue(()))
    }

    /// Workspace for hashes of already proved plain native leaves and exact values.
    #[doc(hidden)]
    #[must_use]
    pub fn proved_plain_native_identity_workspace(
        native: &crate::StoredNativeValue<'_>,
        text_scan: usize,
    ) -> usize {
        super::source::proved_plain_native_identity_workspace(native, text_scan)
    }

    /// Checks the identifier of a Name claim using its checked role and text leaves.
    ///
    /// # Errors
    /// Original identifier, source, or admission refusal.
    #[doc(hidden)]
    pub fn validate_proved_name_identity(
        context: &precision_wire_model::SourceContext<'_>,
        declared: ClaimId,
        inputs: &crate::StoredClaimIdentityInputs,
        text: &dyn crate::StoredClaimIdentityText<'_>,
        shares_live_admission: bool,
    ) -> Result<ControlFlow<()>, ClaimSourceError> {
        let ControlFlow::Continue(derived) =
            inputs.derive_proved_name(context, text, shares_live_admission)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        super::claim_validation::validate_claim_identity(declared, derived)?;
        Ok(ControlFlow::Continue(()))
    }

    /// Fully admitted caller workspace for the proved Name identity.
    #[doc(hidden)]
    #[must_use]
    pub fn proved_name_identity_workspace(text_scan: usize, shares_live_admission: bool) -> usize {
        super::source::proved_native_identity_workspace(None, text_scan, shares_live_admission)
    }

    /// Reads the declared identifier and element under the supplied source account.
    ///
    /// This typed field read is used after a stored row has been canonically verified.
    /// The fields alone do not certify the claim or its content-derived identity.
    ///
    /// # Errors
    /// Original field, admission, or source protocol refusal.
    pub fn read_source_keys(
        context: &precision_wire_model::SourceContext<'_>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<
        std::ops::ControlFlow<(), (ClaimId, crate::Element)>,
        super::ClaimSourceFactsError<std::convert::Infallible>,
    > {
        super::source::read_claim_keys(context, source).map_err(Into::into)
    }
}

impl TryFrom<ClaimWire> for Claim {
    type Error = ClaimError;

    fn try_from(wire: ClaimWire) -> Result<Self, Self::Error> {
        Self::from_stored()
            .id(wire.id)
            .content(wire.content)
            .status(wire.status)
            .build()
    }
}
/// Refusal of a streamed claim: its stored fields, or the identifier they do not derive.
#[derive(Debug, thiserror::Error)]
pub enum ClaimSourceError {
    /// Original fixed source, typed identity or cumulative workspace failure.
    #[error("claim source identity projection failed")]
    Projection(#[from] super::source::ContentProjectionError),
    /// Original direct-model entrance or checked delivery failure.
    #[error("claim source model delivery failed")]
    Model(
        #[source]
        precision_wire_model::ModelProjectionError<
            <ClaimWire as precision_wire_model::SourceModel>::Error,
        >,
    ),
    /// The stored fields are not a valid declaration.
    #[error("claim source fields are invalid")]
    Wire(#[source] <ClaimWire as precision_wire_model::SourceModel>::Error),
    /// The stored identifier is not the one the content derives.
    #[error("claim source is not a valid claim")]
    Claim(#[from] ClaimError),
}

impl ClaimSourceError {
    /// Whether the original object has the wrong shape or an undeclared top-level member.
    ///
    /// This describes the declaration only. The caller must establish the origin of the object.
    #[doc(hidden)]
    #[must_use]
    pub const fn rejects_stored_shape(&self) -> bool {
        use precision_wire_model::{CollectionSourceError, ObjectModelError};

        matches!(
            self,
            Self::Wire(
                ObjectModelError::Shape(_)
                    | ObjectModelError::Members(CollectionSourceError::Element {
                        source: ClaimWireSourceError::Unknown { .. },
                        ..
                    })
            )
        )
    }

    /// Carries a failure from replaying the identifier of a validated stored Claim.
    #[doc(hidden)]
    pub fn stored_id(source: <ClaimId as precision_wire_model::SourceModel>::Error) -> Self {
        Self::stored_field(ClaimWireSourceError::Field0 {
            source: Box::new(precision_wire_model::ModelProjectionError::Domain { source }),
        })
    }

    /// Carries a failure from replaying the content of a validated stored Claim.
    #[doc(hidden)]
    pub fn stored_content(
        source: <ClaimContent as precision_wire_model::SourceModel>::Error,
    ) -> Self {
        Self::stored_field(ClaimWireSourceError::Field1 {
            source: Box::new(precision_wire_model::ModelProjectionError::Domain { source }),
        })
    }

    /// Carries a failure from replaying the status of a validated stored Claim.
    #[doc(hidden)]
    pub fn stored_status(
        source: <ClaimStatus as precision_wire_model::SourceModel>::Error,
    ) -> Self {
        Self::stored_field(ClaimWireSourceError::Field2 {
            source: Box::new(precision_wire_model::ModelProjectionError::Domain { source }),
        })
    }

    fn stored_field(source: ClaimWireSourceError) -> Self {
        Self::Wire(precision_wire_model::ObjectModelError::Declaration { source })
    }

    /// Keeps the checked source occurrence in a detached declaration failure.
    #[doc(hidden)]
    pub fn at_stored_member(self, index: usize) -> Self {
        use precision_wire_model::{CollectionSourceError, ObjectModelError};

        match self {
            Self::Wire(ObjectModelError::Declaration { source }) => {
                Self::Wire(ObjectModelError::Members(CollectionSourceError::Element {
                    index,
                    source,
                }))
            }
            source => source,
        }
    }

    fn visit_diagnostics(
        &mut self,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match self {
            Self::Projection(source) => source.visit_diagnostics(visitor),
            Self::Model(source) => source.visit_diagnostics(
                <ClaimWire as precision_wire_model::SourceModel>::visit_source_failure_diagnostics,
                visitor,
            ),
            Self::Wire(source) => {
                <ClaimWire as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
                    source, visitor,
                )
            }
            Self::Claim(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    fn classify(&self) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::{SourceFailureClass, SourceModel};
        match self {
            Self::Projection(source) => match source.classify() {
                SourceFailureClass::Operational => SourceFailureClass::Operational,
                SourceFailureClass::SemanticRejection | SourceFailureClass::Unknown => {
                    SourceFailureClass::Unknown
                }
            },
            Self::Model(source) => source.classify(ClaimWire::classify_source_failure),
            Self::Wire(source) => ClaimWire::classify_source_failure(source),
            Self::Claim(_) => SourceFailureClass::SemanticRejection,
        }
    }
}

/// Streamed construction: the stored fields construct the claim, and the identifier is checked against the content
/// that the identifier hasher derives from the constructed content.
impl precision_wire_model::SourceConstruction for Claim {
    type Value = Self;

    fn construct_direct(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimSourceError>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, ClaimSourceError> {
        let std::ops::ControlFlow::Continue(wire) =
            operation.with_child(ClaimSourceError::Wire, |child| {
                <ClaimWire as precision_wire_model::SourceConstruction>::construct_direct(
                    child, source,
                )
            })?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        match Claim::try_from(wire) {
            Ok(claim) => Ok(std::ops::ControlFlow::Continue(claim)),
            Err(source) => operation
                .fail(source.into())
                .map(|_| std::ops::ControlFlow::Break(())),
        }
    }
}

impl precision_wire_model::BufferedSourceConstruction for Claim {
    type Value = Self;

    fn construct_buffered(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimSourceError>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, ClaimSourceError> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            operation,
            source.node(),
        )
    }
}

impl precision_wire_model::SourceModel for Claim {
    type Error = ClaimSourceError;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        source.visit_diagnostics(visitor)
    }

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn with_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        super::source::with_claim_source(operation, source, visitor)
    }
}

impl precision_wire_model::BufferedSourceModel for Claim {
    type Error = ClaimSourceError;

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        source.visit_diagnostics(visitor)
    }

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        source.classify()
    }

    fn with_buffered_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        <Self as precision_wire_model::SourceModel>::with_source(operation, source.node(), visitor)
    }
}
