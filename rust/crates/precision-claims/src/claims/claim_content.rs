use std::ops::ControlFlow;

use precision_attribution::{DecisionOrigin, TrackedAttribution, TrackingLevel};
use precision_resource_bounds::ResourceBound;
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

use super::ClaimDecision;
use super::claim_content_wire::{ClaimContentWire, ClaimContentWireSourceError};
use super::claim_id::ClaimId;
use super::claim_validation::{ClaimTargetStage, validate_claim_subject};
use super::error::ClaimError;
use super::id_hasher::IdHasher;
use crate::facts::{Element, FactKey};
use crate::provenance::{EvidenceClass, EvidenceDetail, ImageAnchor, Producer, SourceClass};
use crate::value::{FactValue, NameRole};

/// What a claim asserts and where the assertion comes from; everything that identifies the claim.
///
/// The identifier of the claim derives from this content, so two producers asserting the same thing
/// in the same way hold the same claim. Built with [`ClaimContent::builder`].
/// Decoding checks intrinsic validity; [`Self::admit_dependencies`] applies caller resource policy.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "ClaimContentWire", deny_unknown_fields)]
pub struct ClaimContent {
    wire: ClaimContentWire,
}

impl Serialize for ClaimContent {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.wire.serialize(serializer)
    }
}

impl WireValue for ClaimContent {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.wire, visitor)
    }
}

/// Attribution metadata accepted from one checked named declaration.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum StoredAttributionIdentity {
    /// Only the client was retained.
    Minimal,
    /// The client and decision origin were retained.
    Reduced(DecisionOrigin),
    /// The full record was retained, with a decision origin when participation is present.
    Complete(Option<DecisionOrigin>),
}

impl StoredAttributionIdentity {
    /// Returns the tracking level represented by the checked metadata.
    #[must_use]
    pub const fn level(self) -> TrackingLevel {
        match self {
            Self::Minimal => TrackingLevel::Minimal,
            Self::Reduced(_) => TrackingLevel::Reduced,
            Self::Complete(_) => TrackingLevel::Complete,
        }
    }

    pub(crate) const fn decision_origin(self) -> Option<DecisionOrigin> {
        match self {
            Self::Minimal => None,
            Self::Reduced(origin) | Self::Complete(Some(origin)) => Some(origin),
            Self::Complete(None) => Some(DecisionOrigin::Human),
        }
    }
}

/// Fixed values accepted from one checked, immutable ClaimContent declaration.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct StoredClaimDeclaration {
    /// Validated subject.
    pub element: Element,
    /// Validated explicit anchor, before identity normalization.
    pub anchor: Option<ImageAnchor>,
    /// Validated source classification.
    pub class: SourceClass,
    /// Validated evidence classification.
    pub evidence: EvidenceClass,
    /// Attribution metadata retained only for a validated named layout.
    pub attribution: Option<StoredAttributionIdentity>,
    /// Whether the checked declaration contains a non-null detail.
    pub detail_present: bool,
    /// The checked declaration has no dependency entries.
    pub dependencies_empty: bool,
    /// The checked declaration carries a non-null decision.
    pub decision_present: bool,
    /// The role of a complete, validated named value.
    pub name_role: Option<NameRole>,
}

#[bon::bon]
impl ClaimContent {
    /// Checks a stable stored value and returns the inputs needed for its identity.
    ///
    /// # Errors
    /// Original declaration, semantics, source, admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_identity_inputs(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        super::source::read_stored_identity_inputs(operation, source)
    }

    /// Checks the cross-field semantics after the same stored declaration has validated.
    ///
    /// # Errors
    /// Original semantic, source, admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_identity_inputs_after_declaration(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        super::source::read_stored_identity_inputs_after_declaration(operation, source)
    }

    /// Checks cross-field semantics using the Element already read from this declaration.
    ///
    /// The caller must supply the Element accepted by the ordered validation of this exact
    /// immutable Content source. The Element remains under that caller's memory admission.
    ///
    /// # Errors
    /// Original semantic, source, admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_identity_inputs_for_declared_element(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::SourceNode<'_>,
        element: &Element,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        super::source::read_stored_identity_inputs_for_declared_fields(
            operation,
            source,
            Some(super::source::DeclaredFields {
                element,
                anchor: None,
                name_role: None,
                declaration: None,
                native: None,
            }),
        )
    }

    /// Checks cross-field semantics using the subject fields read from this declaration.
    ///
    /// The caller must supply the Element and optional image anchor accepted by ordered
    /// validation of this exact immutable Content source under the same admission.
    ///
    /// # Errors
    /// Original semantic, source, admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_identity_inputs_for_declared_subject(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::SourceNode<'_>,
        element: &Element,
        anchor: &Option<ImageAnchor>,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        Self::read_stored_identity_inputs_for_declared_fields(
            operation, source, element, anchor, None,
        )
    }

    /// Checks cross-field semantics using fields accepted from this exact immutable declaration.
    ///
    /// A supplied role certifies that the entire Name value, including its bounded text, has
    /// validated. The element, anchor and role must belong to this same admitted source.
    ///
    /// # Errors
    /// Original semantic, source, admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_identity_inputs_for_declared_fields(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::SourceNode<'_>,
        element: &Element,
        anchor: &Option<ImageAnchor>,
        name_role: Option<NameRole>,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        super::source::read_stored_identity_inputs_for_declared_fields(
            operation,
            source,
            Some(super::source::DeclaredFields {
                element,
                anchor: Some(anchor),
                name_role,
                declaration: None,
                native: None,
            }),
        )
    }

    /// Checks semantics with fixed fields already accepted from this exact immutable source.
    ///
    /// The declaration must come from the ordered validation of this Content under the
    /// original admission. A supplied Name role also certifies its bounded text.
    ///
    /// # Errors
    /// Original semantic, source, admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_identity_inputs_for_declaration(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::SourceNode<'_>,
        declaration: &StoredClaimDeclaration,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        Self::read_stored_identity_inputs_with_native_value(operation, source, declaration, None)
    }

    /// Checks semantics using a native value proved by the same stored declaration.
    ///
    /// When present, the proof must belong to this exact immutable value field and account.
    ///
    /// # Errors
    /// Original semantic, source, admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_identity_inputs_with_native_value(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::SourceNode<'_>,
        declaration: &StoredClaimDeclaration,
        native: Option<&crate::StoredNativeValue<'_>>,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        super::source::read_stored_identity_inputs_for_declared_fields(
            operation,
            source,
            Some(super::source::DeclaredFields::from_declaration(
                declaration,
                native,
            )),
        )
    }

    /// Checks the semantics of a native fact whose complete declaration is already proved.
    ///
    /// The proof must belong to this immutable declaration and its original source account.
    /// The declaration must have empty dependencies, no decision and no Name role.
    /// When the original provider permits shared live admission, the caller admits
    /// the native cursor and reply, which have disjoint live phases.
    ///
    /// # Errors
    /// Original semantic, source admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_native_identity_inputs(
        context: &precision_wire_model::SourceContext<'_>,
        declaration: &StoredClaimDeclaration,
        native: &crate::StoredNativeValue<'_>,
        shares_live_admission: bool,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        if declaration.decision_present
            || !declaration.dependencies_empty
            || declaration.name_role.is_some()
        {
            return Err(ClaimContentSourceError::UnreportedTypedFailure);
        }
        super::source::read_stored_native_identity_inputs(
            context,
            declaration,
            native,
            shares_live_admission,
        )
    }

    /// Workspace for validating a proved native assertion and building its identity inputs.
    #[doc(hidden)]
    #[must_use]
    pub fn stored_native_identity_workspace(native: &crate::StoredNativeValue<'_>) -> usize {
        super::source::stored_native_identity_workspace(native)
    }

    /// Validates a proved native declaration under its original checkpoints and entry limit.
    ///
    /// The caller admits the native cursor and reply. The supplied admission is
    /// called after subject validation, before constructing the identity inputs.
    ///
    /// # Errors
    /// The caller-selected admission or original model refusal.
    #[doc(hidden)]
    pub fn read_proved_native_identity_using<Failure>(
        declaration: &StoredClaimDeclaration,
        native: &crate::StoredNativeValue<'_>,
        checkpoint: impl FnMut(
            Option<precision_wire_model::SourcePosition>,
        )
            -> Result<ControlFlow<()>, precision_wire_model::ProjectionError>,
        admit_empty: impl FnOnce() -> Result<ControlFlow<()>, Failure>,
        map_domain: impl FnOnce(ClaimContentSourceError) -> Failure,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, Failure> {
        if declaration.decision_present
            || !declaration.dependencies_empty
            || declaration.name_role.is_some()
        {
            return Err(map_domain(ClaimContentSourceError::UnreportedTypedFailure));
        }
        super::source::read_proved_native_identity_using(
            declaration,
            native,
            checkpoint,
            admit_empty,
            map_domain,
        )
    }

    /// Checks the semantics of a proved Name with empty dependencies and no decision.
    /// The same checked immutable declaration owns the Name and all fixed fields.
    ///
    /// # Errors
    /// Original semantic, admission or checkpoint refusal.
    #[doc(hidden)]
    pub fn read_stored_name_identity_inputs(
        context: &precision_wire_model::SourceContext<'_>,
        declaration: &StoredClaimDeclaration,
        shares_live_admission: bool,
    ) -> Result<ControlFlow<(), crate::StoredClaimIdentityInputs>, ClaimContentSourceError> {
        if declaration.decision_present
            || !declaration.dependencies_empty
            || declaration.name_role.is_none()
        {
            return Err(ClaimContentSourceError::UnreportedTypedFailure);
        }
        super::source::read_stored_name_identity_inputs(context, declaration, shares_live_admission)
    }

    /// Workspace for the already proved Name semantics and identity inputs.
    #[doc(hidden)]
    #[must_use]
    pub fn stored_name_identity_workspace() -> usize {
        super::source::stored_name_identity_workspace()
    }

    /// Content of a claim asserting `value` about `element`.
    ///
    /// `dependencies` lists the individually derived fact slots, sorted without duplicates.
    /// Address subjects infer their image anchor when none is supplied.
    /// Independent types carry a source image only through an explicit anchor.
    ///
    /// # Errors
    ///
    /// [`ClaimError::AddressRequired`] when an address-only fact names an independent type.
    /// [`ClaimError::SwitchLayout`] when the table and dispatch belong to different stages.
    /// [`ClaimError::SwitchTargetStageMismatch`] when a switch target crosses image stages.
    /// [`ClaimError::ReferenceStageMismatch`] when a reference crosses image stages.
    /// [`ClaimError::TargetStageMismatch`] when a call target names another image stage.
    /// [`ClaimError::TooManyDependencies`] when distinct slots exceed the configured entry count.
    /// [`ClaimError::DependencyResource`] when retained dependency storage exceeds its budget.
    /// [`ClaimError::FunctionBody`] when function coverage does not contain its entry in the same image stage.
    /// [`ClaimError::Decision`] for nonhuman or unrelated resolution metadata.
    /// [`ClaimError::DecisionMemberStageMismatch`] when the examined member belongs to another stage.
    #[builder(finish_fn = build)]
    pub fn new<A: precision_resource_bounds::ResourceAdmission + ?Sized>(
        element: Element,
        value: FactValue,
        source: SourceClass,
        producer: Producer,
        attribution: TrackedAttribution,
        evidence: EvidenceClass,
        anchor: Option<ImageAnchor>,
        detail: Option<EvidenceDetail>,
        #[builder(default)] dependencies: Vec<FactKey>,
        decision: Option<ClaimDecision>,
        bounds: &A,
    ) -> Result<Self, ClaimError>
    where
        ClaimError: From<A::Error>,
    {
        let content = Self::from_wire(ClaimContentWire {
            element,
            value,
            source,
            producer,
            attribution,
            evidence,
            anchor,
            detail,
            dependencies,
            decision,
        })?;
        content.admit_dependencies(bounds)?;
        Ok(content)
    }

    fn from_wire(wire: ClaimContentWire) -> Result<Self, ClaimError> {
        let ClaimContentWire {
            element,
            mut value,
            source,
            producer,
            attribution,
            evidence,
            anchor,
            detail,
            mut dependencies,
            decision,
        } = wire;
        if let FactValue::DataType { assertion } = &mut value {
            assertion.normalize();
        }
        if let Some(decision) = &decision {
            decision.validate_for(&value, source)?;
        }
        if let Some(address) = validate_claim_subject(
            element,
            value.kind(),
            decision.as_ref().and_then(ClaimDecision::member),
        )? {
            if let FactValue::FunctionBoundaries { body } = &value {
                body.validate_entry(address)?;
            }
            if let FactValue::CallTargets { targets } = &value
                && let Some(error) = targets
                    .members()
                    .iter()
                    .find_map(|target| ClaimTargetStage::Call.validate(address, *target).err())
            {
                return Err(error);
            }
            if let FactValue::CrossReferences { assertion } = &value {
                ClaimTargetStage::Reference.validate(address, assertion.reference().target())?;
            }
            if let FactValue::SwitchLayout { layout } = &value {
                layout.validate_dispatch(address)?;
            }
            if let FactValue::SwitchTargets { targets } = &value
                && let Some(error) = targets
                    .members()
                    .iter()
                    .find_map(|target| ClaimTargetStage::Switch.validate(address, *target).err())
            {
                return Err(error);
            }
        }
        super::dependency_order::normalize_dependencies(&mut dependencies);
        Ok(Self {
            wire: ClaimContentWire {
                element,
                value,
                source,
                producer,
                attribution,
                evidence,
                anchor: anchor.filter(|source| !source.matches(element)),
                detail,
                dependencies,
                decision,
            },
        })
    }
}

impl ClaimContent {
    /// Admits the complete normalized dependency list under the caller's resource policy.
    ///
    /// # Errors
    /// Configured entry-count, retained-memory or checked accounting refusal.
    pub fn admit_dependencies<A: precision_resource_bounds::ResourceAdmission + ?Sized>(
        &self,
        bounds: &A,
    ) -> Result<(), A::Error> {
        bounds.check(
            ResourceBound::EntryCount,
            self.wire.dependencies.len() as u64,
        )?;
        let mut bytes = 0;
        for _ in &self.wire.dependencies {
            bytes = bounds.checked_total(
                ResourceBound::PassMemory,
                bytes,
                size_of::<FactKey>() as u64,
            )?;
        }
        Ok(())
    }

    /// Element the claim is about.
    #[must_use]
    pub const fn element(&self) -> Element {
        self.wire.element
    }

    /// Value the claim asserts.
    #[must_use]
    pub const fn value(&self) -> &FactValue {
        &self.wire.value
    }

    /// Fact slot the claim competes in.
    #[must_use]
    pub const fn fact(&self) -> FactKey {
        let key = FactKey::builder()
            .element(self.wire.element)
            .kind(self.wire.value.kind())
            .build();
        match self.wire.value.component() {
            Some(component) => key.with_component(component),
            None => key,
        }
    }

    /// Class of the source the claim comes from.
    #[must_use]
    pub const fn source(&self) -> SourceClass {
        self.wire.source
    }

    /// Producer of the claim.
    #[must_use]
    pub const fn producer(&self) -> &Producer {
        &self.wire.producer
    }

    /// Attribution of the claim at the tracking level it was recorded with.
    #[must_use]
    pub const fn attribution(&self) -> &TrackedAttribution {
        &self.wire.attribution
    }

    /// How firmly the claim binds to the bytes within its source class.
    #[must_use]
    pub const fn evidence(&self) -> EvidenceClass {
        self.wire.evidence
    }

    /// Explicit source image, or the inferred address image; independent types imply none.
    #[must_use]
    pub const fn anchor(&self) -> Option<ImageAnchor> {
        match self.wire.anchor {
            Some(anchor) => Some(anchor),
            None => ImageAnchor::for_element(self.wire.element),
        }
    }

    /// Reason the producer gives for the claim.
    #[must_use]
    pub const fn detail(&self) -> Option<&EvidenceDetail> {
        self.wire.detail.as_ref()
    }

    /// Fact slots this claim individually derives from, sorted.
    ///
    /// Empty defers to the owning namespace's read certificate.
    #[must_use]
    pub fn dependencies(&self) -> &[FactKey] {
        &self.wire.dependencies
    }

    /// Examined assertions explicitly superseded by this human resolution claim.
    #[must_use]
    pub const fn decision(&self) -> Option<&ClaimDecision> {
        self.wire.decision.as_ref()
    }

    /// Identifier this content derives.
    #[must_use]
    pub fn id(&self) -> ClaimId {
        let Ok(ControlFlow::Continue(identity)) = super::content_identity::content_id(self);
        identity
    }
}

impl super::content_identity::ContentIdentity for ClaimContent {
    type Error = std::convert::Infallible;
    type Stop = std::convert::Infallible;

    fn with_frame(
        &self,
        hash: impl FnOnce() -> Result<ControlFlow<Self::Stop, ClaimId>, Self::Error>,
    ) -> Result<ControlFlow<Self::Stop, ClaimId>, Self::Error> {
        hash()
    }

    fn append_fact(&self, hasher: &mut IdHasher) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        hasher.fact_key(&ClaimContent::fact(self));
        Ok(ControlFlow::Continue(()))
    }

    fn append_value(&self, hasher: &mut IdHasher) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        match &self.wire.value {
            FactValue::CallingConvention { assertion } => hasher.convention(assertion),
            FactValue::DataType { assertion } => hasher.data_type(assertion),
            FactValue::Prototype { assertion } => hasher.prototype(assertion),
            FactValue::SwitchLayout { layout } => {
                hasher.switch_layout(layout);
            }
            FactValue::SwitchTargets { targets } | FactValue::CallTargets { targets } => {
                hasher.target_set(targets);
            }
            FactValue::CrossReferences { assertion } => {
                hasher.reference_assertion(assertion);
            }
            FactValue::Name { name, role } => {
                let Ok(ControlFlow::Continue(())) = hasher.name_from(name.as_str(), *role);
            }
            FactValue::Comment { text } => hasher.text(text.as_str()),
            FactValue::NoReturn { behavior } => hasher.text(behavior.name()),
            FactValue::FunctionBoundaries { body } => {
                hasher.ranges(body.ranges().copied());
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    fn append_source_class(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        hasher.text(self.wire.source.name());
        Ok(ControlFlow::Continue(()))
    }

    fn append_producer(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        hasher.producer_from(
            self.wire.producer.name().as_str(),
            self.wire.producer.version().as_str(),
        )
    }

    fn append_attribution(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        hasher.text(self.wire.attribution.level().name());
        for entry in self.wire.attribution.entry_views() {
            let Ok(ControlFlow::Continue(())) =
                hasher.attribution_entry_from(entry.field(), entry.value());
        }
        Ok(ControlFlow::Continue(()))
    }

    fn append_evidence(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        hasher.text(self.wire.evidence.name());
        Ok(ControlFlow::Continue(()))
    }

    fn append_detail(&self, hasher: &mut IdHasher) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        hasher.optional_text_from(
            self.wire
                .detail
                .as_ref()
                .map(precision_bounded_text::BoundedText::as_str),
        )
    }

    fn append_dependencies(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        hasher.elements_from(
            self.wire.dependencies.iter().copied(),
            |hasher, dependency| {
                hasher.fact_key(&dependency);
            },
        )
    }

    fn append_anchor(&self, hasher: &mut IdHasher) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        if let Some(anchor) = self.wire.anchor {
            hasher.image_anchor(anchor);
        }
        Ok(ControlFlow::Continue(()))
    }

    fn append_decision(
        &self,
        hasher: &mut IdHasher,
    ) -> Result<ControlFlow<Self::Stop>, Self::Error> {
        match &self.wire.decision {
            Some(decision) => hasher.decision_from(
                decision.conflict(),
                decision.member(),
                decision.predecessors().iter().copied(),
            ),
            None => Ok(ControlFlow::Continue(())),
        }
    }
}
impl TryFrom<ClaimContentWire> for ClaimContent {
    type Error = ClaimError;

    fn try_from(wire: ClaimContentWire) -> Result<Self, Self::Error> {
        Self::from_wire(wire)
    }
}

/// Refusal of a streamed claim content: its wire form, its owned validity, or the dependency canonical order.
#[derive(Debug, thiserror::Error)]
pub enum ClaimContentSourceError {
    /// A claimed typed stop had no retained cause.
    #[error("claim content typed stop has no returned cause")]
    UnreportedTypedFailure,
    /// Original typed semantic-field replay or cumulative workspace refusal.
    #[error("claim content semantic source projection failed")]
    Projection(#[from] super::source::ContentProjectionError),
    /// The wire form is not a valid declaration.
    #[error("claim content source wire form is invalid")]
    Wire(#[source] <ClaimContentWire as precision_wire_model::SourceModel>::Error),
    /// The content is not valid as an owned claim.
    #[error("claim content source is not a valid claim")]
    Claim(#[from] ClaimError),
    /// The dependencies are not strictly increasing: out of order or repeated.
    #[error("claim content dependencies are out of canonical order")]
    NotCanonical(#[from] precision_wire_model::CanonicalSequenceError),
    /// The entry budget refuses the dependency count, as the owned content does.
    #[error("claim content source dependency entries refused")]
    Entries(#[from] precision_wire_model::ScratchRefusal),
}

impl ClaimContentSourceError {
    fn stored_field(source: ClaimContentWireSourceError) -> Self {
        Self::Wire(precision_wire_model::ObjectModelError::Declaration { source })
    }

    /// Places a detached field refusal at its actual position in the original object.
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
            Self::Wire(source) => <ClaimContentWire as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor),
            Self::UnreportedTypedFailure | Self::Claim(_) | Self::NotCanonical(_) | Self::Entries(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    fn classify(&self) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::{SourceFailureClass, SourceModel};
        match self {
            Self::UnreportedTypedFailure | Self::Entries(_) => SourceFailureClass::Operational,
            Self::Projection(source) => match source.classify() {
                SourceFailureClass::Operational => SourceFailureClass::Operational,
                SourceFailureClass::SemanticRejection | SourceFailureClass::Unknown => {
                    SourceFailureClass::Unknown
                }
            },
            Self::Wire(source) => ClaimContentWire::classify_source_failure(source),
            Self::Claim(_) | Self::NotCanonical(_) => SourceFailureClass::SemanticRejection,
        }
    }
}

macro_rules! stored_field_errors {
    ($($function:ident: $model:ty => $field:ident),+ $(,)?) => {
        impl ClaimContentSourceError {
            $(
                /// Preserves a member's domain error when replaying a checked stored object.
                #[doc(hidden)]
                pub fn $function(source: <$model as precision_wire_model::SourceModel>::Error) -> Self {
                    Self::stored_field(ClaimContentWireSourceError::$field {
                        source: Box::new(precision_wire_model::ModelProjectionError::Domain { source }),
                    })
                }
            )+
        }
    };
}

stored_field_errors! {
    stored_element: Element => Field0,
    stored_value: FactValue => Field1,
    stored_source: SourceClass => Field2,
    stored_producer: Producer => Field3,
    stored_attribution: TrackedAttribution => Field4,
    stored_evidence: EvidenceClass => Field5,
    stored_anchor: Option<ImageAnchor> => Field6,
    stored_detail: Option<EvidenceDetail> => Field7,
    stored_dependencies: Vec<FactKey> => Field8,
    stored_decision: Option<ClaimDecision> => Field9,
}

/// Streamed construction: the dependency list is refused as `NotCanonical` unless strictly increasing, after the wire form
/// and the owned validity have been checked, so `NotCanonical` surfaces last.
impl precision_wire_model::SourceConstruction for ClaimContent {
    type Value = Self;

    fn construct_direct(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, ClaimContentSourceError> {
        let std::ops::ControlFlow::Continue(wire) =
            operation.with_child(ClaimContentSourceError::Wire, |child| {
                <ClaimContentWire as precision_wire_model::SourceConstruction>::construct_direct(
                    child, source,
                )
            })?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let mut order = precision_wire_model::CanonicalSequence::new();
        for dependency in wire.dependencies.iter().copied() {
            order.admit_related(dependency, |previous, next| previous < next);
        }
        let verdict = order.finish();
        let claim = match ClaimContent::try_from(wire) {
            Ok(claim) => claim,
            Err(source) => {
                return operation
                    .fail(source.into())
                    .map(|_| std::ops::ControlFlow::Break(()));
            }
        };
        if let Err(source) = operation
            .context()
            .admit_entries(claim.dependencies().len() as u64)
            .map_err(ClaimContentSourceError::Entries)
        {
            return operation
                .fail(source)
                .map(|_| std::ops::ControlFlow::Break(()));
        }
        if let Err(source) = verdict {
            return operation
                .fail(source.into())
                .map(|_| std::ops::ControlFlow::Break(()));
        }
        Ok(std::ops::ControlFlow::Continue(claim))
    }
}

impl precision_wire_model::BufferedSourceConstruction for ClaimContent {
    type Value = Self;

    fn construct_buffered(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, ClaimContentSourceError> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            operation,
            source.node(),
        )
    }
}

impl precision_wire_model::SourceModel for ClaimContent {
    type Error = ClaimContentSourceError;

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
        super::source::with_content_source(operation, source, visitor)
    }
}

impl precision_wire_model::BufferedSourceModel for ClaimContent {
    type Error = ClaimContentSourceError;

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

#[cfg(test)]
mod tests {
    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    use std::error::Error;

    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    use super::{ClaimContent, ClaimError};
    use crate::facts::{Element, FactKey, FactKind};
    use crate::provenance::{EvidenceClass, Producer, ProducerName, ProducerVersion, SourceClass};
    use crate::value::{CommentText, FactValue, NameRole, SymbolName};

    fn element_of(input: &[u8], address: u64) -> Element {
        Element::new(
            InputIdentity::of_content(input),
            StageAddress::RuntimeImage(VirtualAddress::new(address)),
        )
    }

    fn element(address: u64) -> Element {
        element_of(b"image", address)
    }

    fn name_value(name: &str) -> FactValue {
        FactValue::Name {
            name: SymbolName::new(name).unwrap(),
            role: NameRole::Primary,
        }
    }

    fn attribution(author: &str) -> precision_attribution::TrackedAttribution {
        let record = AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new(author).unwrap())
            .build();
        TrackingLevel::Complete.project(&record)
    }

    fn producer() -> Producer {
        Producer::builder()
            .name(ProducerName::new("pdb-import").unwrap())
            .version(ProducerVersion::new("1.0.0").unwrap())
            .build()
    }

    fn content(value: FactValue, author: &str) -> ClaimContent {
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(element(0x1000))
            .value(value)
            .source(SourceClass::DebugInformation)
            .producer(producer())
            .attribution(attribution(author))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap()
    }

    #[test]
    fn authoritative_wire_fields_preserve_defaults_omissions_and_claim_identity() {
        let original = content(name_value("wire-shape"), "author");
        let expected = serde_json::to_value(&original).unwrap();
        let object = expected.as_object().unwrap();
        assert_eq!(object.len(), 6);
        for field in [
            "element",
            "value",
            "source",
            "producer",
            "attribution",
            "evidence",
        ] {
            assert!(object.contains_key(field), "{field}");
        }
        let mut explicit_defaults = expected.clone();
        for field in ["anchor", "detail", "decision"] {
            explicit_defaults[field] = serde_json::Value::Null;
        }
        explicit_defaults["dependencies"] = serde_json::json!([]);
        let decoded: ClaimContent = serde_json::from_value(explicit_defaults).unwrap();
        assert_eq!(decoded, original);
        assert_eq!(decoded.id(), original.id());
        assert_eq!(serde_json::to_value(&decoded).unwrap(), expected);
        let mut unknown = expected.clone();
        unknown["wire"] = serde_json::json!({});
        assert!(serde_json::from_value::<ClaimContent>(unknown).is_err());

        let claim = crate::Claim::new(decoded);
        let stored = serde_json::to_value(&claim).unwrap();
        assert_eq!(stored.as_object().unwrap().len(), 3);
        assert_eq!(stored["content"], expected);
        let read_back: crate::Claim = serde_json::from_value(stored).unwrap();
        assert_eq!(read_back, claim);
        assert_eq!(read_back.retracted().id(), claim.id());
    }

    #[test]
    fn the_same_content_derives_the_same_identifier() {
        assert_eq!(
            content(name_value("main"), "a").id(),
            content(name_value("main"), "a").id()
        );
    }

    #[test]
    fn borrowed_attribution_preserves_the_typed_claim_identifier_framing() {
        use super::super::constants::CLAIM_ID_DOMAIN;
        use super::super::id_hasher::IdHasher;
        use precision_attribution::{DecisionOrigin, LlmParticipation, ModelName};

        let record = AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("author").unwrap())
            .llm(LlmParticipation::new(
                Some(ModelName::new("model").unwrap()),
                DecisionOrigin::Llm,
            ))
            .build();
        for (level, entries) in [
            (
                TrackingLevel::Complete,
                vec![
                    ("client", "cli"),
                    ("author", "author"),
                    ("llm-presence", "present"),
                    ("model", "model"),
                    ("decision-origin", "llm"),
                ],
            ),
            (
                TrackingLevel::Reduced,
                vec![("client", "cli"), ("decision-origin", "llm")],
            ),
            (TrackingLevel::Minimal, vec![("client", "cli")]),
        ] {
            let mut claim = content(name_value("main"), "unused");
            claim.wire.attribution = level.project(&record);
            let mut expected = IdHasher::new(CLAIM_ID_DOMAIN);
            expected.fact_key(&claim.fact());
            expected.text("main");
            expected.text(NameRole::Primary.name());
            expected.text(claim.source().name());
            expected.text(claim.producer().name().as_str());
            expected.text(claim.producer().version().as_str());
            expected.text(level.name());
            for (field, value) in entries {
                expected.text(field);
                expected.text(value);
            }
            expected.text(claim.evidence().name());
            expected.number(0);
            expected.number(0);
            assert_eq!(claim.id(), crate::ClaimId::from_digest(expected.finish()));
        }
    }

    #[test]
    fn each_part_of_the_content_changes_the_identifier() {
        let base = content(name_value("main"), "a");
        assert_ne!(base.id(), content(name_value("start"), "a").id());
        assert_ne!(base.id(), content(name_value("main"), "b").id());
        let other_input = ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(element_of(b"another build", 0x1000))
            .value(name_value("main"))
            .source(SourceClass::DebugInformation)
            .producer(producer())
            .attribution(attribution("a"))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        assert_ne!(base.id(), other_input.id());
        let other_address = ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(element(0x2000))
            .value(name_value("main"))
            .source(SourceClass::DebugInformation)
            .producer(producer())
            .attribution(attribution("a"))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap();
        assert_ne!(base.id(), other_address.id());
    }

    #[test]
    fn a_name_and_a_comment_with_the_same_text_have_other_identifiers() {
        let comment = FactValue::Comment {
            text: CommentText::new("main").unwrap(),
        };
        assert_ne!(
            content(name_value("main"), "a").id(),
            content(comment, "a").id()
        );
    }

    #[test]
    fn dependencies_are_sorted_and_freed_of_duplicates() {
        let low = FactKey::builder()
            .element(element(1))
            .kind(FactKind::Name)
            .build();
        let high = FactKey::builder()
            .element(element(2))
            .kind(FactKind::Name)
            .build();
        let built = ClaimContent::builder()
            .bounds(&ResourceBounds::builder().entry_count(2).build())
            .element(element(0x1000))
            .value(name_value("main"))
            .source(SourceClass::AnalysisHeuristic)
            .producer(producer())
            .attribution(attribution("a"))
            .evidence(EvidenceClass::Unanchored)
            .dependencies([high, low, high].into_iter().cycle().take(300).collect())
            .build()
            .unwrap();
        assert_eq!(built.dependencies(), [low, high]);
    }

    fn dependency_claim<A: precision_resource_bounds::ResourceAdmission + ?Sized>(
        count: u64,
        bounds: &A,
    ) -> Result<ClaimContent, ClaimError>
    where
        ClaimError: From<A::Error>,
    {
        let dependencies = (0..count)
            .map(|index| {
                FactKey::builder()
                    .element(element(index))
                    .kind(FactKind::Name)
                    .build()
            })
            .collect();
        ClaimContent::builder()
            .bounds(bounds)
            .element(element(0x1000))
            .value(name_value("main"))
            .source(SourceClass::AnalysisHeuristic)
            .producer(producer())
            .attribution(attribution("a"))
            .evidence(EvidenceClass::Unanchored)
            .dependencies(dependencies)
            .build()
    }

    #[test]
    fn dependency_count_is_liftable_and_refusal_retains_its_native_source() {
        for limit in [0, 1, 257, 300] {
            let bounds = ResourceBounds::builder().entry_count(limit).build();
            assert_eq!(
                dependency_claim(limit, &bounds)
                    .unwrap()
                    .dependencies()
                    .len() as u64,
                limit
            );
            let refused = dependency_claim(limit + 1, &bounds).unwrap_err();
            assert!(
                matches!(refused, ClaimError::TooManyDependencies { count, max, .. }
                if count == limit + 1 && max == limit)
            );
            assert_eq!(
                refused
                    .source()
                    .unwrap()
                    .downcast_ref::<ResourceBoundError>(),
                Some(&ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit,
                    attempted: limit + 1,
                })
            );
        }
    }

    #[test]
    fn checked_claim_construction_retains_a_caught_whole_run_refusal() {
        use precision_resource_bounds::{BoundRole, ResourceRunError, ResourceRunOwner};
        let bounds = ResourceBounds::builder().entry_count(1).build();
        let declarations = [
            (ResourceBound::EntryCount, BoundRole::Attestation),
            (ResourceBound::PassMemory, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let resources = owner.resources();
        assert!(matches!(
            dependency_claim(2, &resources),
            Err(ClaimError::TooManyDependencies {
                count: 2,
                max: 1,
                ..
            })
        ));
        assert_eq!(
            dependency_claim(1, &resources)
                .unwrap()
                .dependencies()
                .len(),
            1
        );
        let cause = ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 1,
            attempted: 2,
        };
        assert_eq!(
            owner.validate_publication(),
            Err(ResourceRunError::Resource(cause))
        );

        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&precision_resource_bounds::BoundDeclarations::default())
            .build();
        assert!(matches!(
            dependency_claim(0, &owner.resources()),
            Err(ClaimError::ResourceAdmission(
                ResourceRunError::Undeclared {
                    bound: ResourceBound::EntryCount
                }
            ))
        ));
        assert_eq!(
            owner.validate_publication(),
            Err(ResourceRunError::Undeclared {
                bound: ResourceBound::EntryCount
            })
        );
    }

    #[test]
    fn resource_settings_never_change_claim_identity_or_canonical_fields() {
        let exact = ResourceBounds::builder().entry_count(7).build();
        let lifted = ResourceBounds::builder().entry_count(300).build();
        let original = dependency_claim(7, &exact).unwrap();
        let admitted = dependency_claim(7, &lifted).unwrap();
        assert_eq!(original.id(), admitted.id());
        assert_eq!(
            serde_json::to_vec(&original).unwrap(),
            serde_json::to_vec(&admitted).unwrap()
        );

        let beyond = dependency_claim(300, &lifted).unwrap();
        let bytes = serde_json::to_vec(&beyond).unwrap();
        let stored: ClaimContent = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(stored, beyond);
        assert_eq!(stored.id(), beyond.id());
        assert!(stored.admit_dependencies(&exact).is_err());
        stored.admit_dependencies(&lifted).unwrap();
    }

    #[test]
    fn retained_dependency_memory_is_admitted_independently_of_entry_count() {
        let slot_bytes = size_of::<FactKey>() as u64;
        let exact = ResourceBounds::builder()
            .entry_count(1)
            .pass_memory_bytes(slot_bytes)
            .build();
        dependency_claim(1, &exact).unwrap();
        let tight = ResourceBounds::builder()
            .entry_count(1)
            .pass_memory_bytes(slot_bytes - 1)
            .build();
        let refused = dependency_claim(1, &tight).unwrap_err();
        assert_eq!(
            refused
                .source()
                .unwrap()
                .downcast_ref::<ResourceBoundError>(),
            Some(&ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: slot_bytes - 1,
                attempted: slot_bytes,
            })
        );
        let overflow = ResourceBoundError::AccountingOverflow {
            bound: ResourceBound::PassMemory,
            current: u64::MAX,
            additional: 1,
        };
        let wrapped = ClaimError::from(overflow);
        assert_eq!(
            wrapped
                .source()
                .unwrap()
                .downcast_ref::<ResourceBoundError>(),
            Some(&overflow)
        );
    }
}
