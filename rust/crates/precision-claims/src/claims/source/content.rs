use std::{
    cell::{Cell, RefCell},
    ops::ControlFlow,
};

use precision_types::TypeId;
use precision_wire_model::{
    ModelOperation, ModelVisitor, Projection, ProjectionError, ScratchGrant, SourceContext,
    SourceModel, SourceNode, SourcePosition, TypedFailureCapture, WireValue,
};

use crate::claims::claim_content::ClaimContentSourceError;
use crate::claims::claim_content_wire::ClaimContentWire;
use crate::claims::claim_validation::{
    validate_claim_subject, validate_decision_assertion, validate_decision_member,
};
use crate::claims::error::ClaimError;
use crate::value::validate_entry_coverage;
use crate::{
    Element, FactKind, ImageAnchor, SourceClass, StoredAttributionIdentity, StoredClaimDeclaration,
    StoredClaimIdentityText, StoredClaimTextLeaf, StoredNativeValue,
};

use super::content_facts::{ContentFacts, DeclaredFields, read_stored_element};
use super::content_fields::ANCHOR_POSITION;
use super::decision_facts::DecisionFacts;
use super::error::ContentProjectionError;
use super::field::read_optional_field;
use super::identity::{
    IdentityAnchor, IdentityFacts, ValueIdentity, identity_after_validation,
    identity_from_proved_text,
};
use super::normalized_content::{NORMALIZED_VIEW_BYTES, NormalizedContent};
use super::value_scope::{ProvedNativeSubject, ValueScope, read_native_value_scope};

/// Hashes an already validated immutable stored Content using only its identity inputs.
pub(super) fn content_identity_from_stored_fields(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), crate::ClaimId>, ClaimContentSourceError> {
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<TypedFailureCapture>>(),
                size_of::<ModelOperation<'_, '_, '_, ClaimContentSourceError>>(),
                size_of::<Element>(),
                size_of::<Option<ImageAnchor>>(),
                size_of::<IdentityAnchor<'_>>(),
                size_of::<Result<ControlFlow<(), Element>, ContentProjectionError>>(),
                size_of::<Result<ControlFlow<(), Option<ImageAnchor>>, ContentProjectionError>>(),
                size_of::<Result<ControlFlow<(), crate::ClaimId>, ClaimContentSourceError>>(),
                size_of::<Result<ControlFlow<(), crate::ClaimId>, ClaimContentSourceError>>(),
                size_of::<Result<ControlFlow<(), crate::ClaimId>, ClaimContentSourceError>>(),
                size_of::<(&SourceContext<'_>, SourceNode<'_>)>(),
            ],
        )
    }
    .map_err(stored_projection_failure)?;
    ModelOperation::raw(context).with_local_construction(
        bytes,
        |_| {
            let ControlFlow::Continue(element) = read_stored_element(context, source)? else {
                return Ok(ControlFlow::Break(()));
            };
            let ControlFlow::Continue(anchor) =
                read_optional_field::<ImageAnchor>(context, source, "anchor", ANCHOR_POSITION)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let anchor = IdentityAnchor::new(
                anchor.as_ref(),
                anchor.is_some_and(|anchor| anchor.matches(element)),
            );
            Ok(identity_after_validation(
                context, source, &element, anchor, None, None,
            )?)
        },
        stored_projection_failure,
        || ClaimContentSourceError::UnreportedTypedFailure,
    )
}

type WireFailure = <ClaimContentWire as SourceModel>::Error;

/// Identity inputs retained from a validated immutable ClaimContent source.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct StoredClaimIdentityInputs {
    element: Element,
    pub(super) anchor: Option<ImageAnchor>,
    pub(super) facts: IdentityFacts,
    omit_anchor: bool,
    normalizes_type: bool,
}

impl StoredClaimIdentityInputs {
    /// Normalized subject that participates in the stored claim identity.
    #[must_use]
    pub const fn element(&self) -> Element {
        self.element
    }

    /// Whether the explicit image anchor is already implied by the claim element.
    #[must_use]
    pub const fn omits_anchor(&self) -> bool {
        self.omit_anchor
    }

    /// Whether the input assertion is normalized to an assigned type.
    #[must_use]
    pub const fn normalizes_type(&self) -> bool {
        self.normalizes_type
    }

    /// Fixed fields retained for canonical comparison after a stored declaration.
    #[doc(hidden)]
    #[must_use]
    pub fn stored_comparison_fields(
        &self,
    ) -> Option<(Option<ImageAnchor>, SourceClass, crate::EvidenceClass)> {
        Some((self.anchor, self.facts.class, self.facts.evidence?))
    }

    /// Checks whether all of the native identity inputs are available as exact proved fields.
    #[doc(hidden)]
    #[must_use]
    pub fn accepts_proved_native_identity(
        &self,
        native: &StoredNativeValue<'_>,
        text: &dyn StoredClaimIdentityText<'_>,
    ) -> bool {
        self.facts.value.kind == native.kind()
            && self.facts.value.component.is_none()
            && self.facts.evidence.is_some()
            && self.facts.detail_present == Some(false)
            && self.facts.dependencies_empty
            && !self.facts.decision_present
            && match self.facts.attribution {
                Some(
                    StoredAttributionIdentity::Minimal | StoredAttributionIdentity::Reduced(_),
                ) => true,
                Some(StoredAttributionIdentity::Complete(Some(_))) => {
                    text.leaf(StoredClaimTextLeaf::Author).is_some()
                        && text.leaf(StoredClaimTextLeaf::Model).is_some()
                }
                Some(StoredAttributionIdentity::Complete(None)) => {
                    text.leaf(StoredClaimTextLeaf::Author).is_some()
                }
                None => false,
            }
    }

    /// Recognizes checked Name declarations whose identity is covered by the text lender.
    #[doc(hidden)]
    #[must_use]
    pub fn accepts_proved_name_identity(&self, text: &dyn StoredClaimIdentityText<'_>) -> bool {
        self.facts.value.kind == FactKind::Name
            && self.facts.value.name_role.is_some()
            && self.facts.evidence.is_some()
            && self.facts.dependencies_empty
            && !self.facts.decision_present
            && self.facts.detail_present
                == Some(text.position(StoredClaimTextLeaf::Detail).is_some())
            && [
                StoredClaimTextLeaf::Name,
                StoredClaimTextLeaf::ProducerName,
                StoredClaimTextLeaf::ProducerVersion,
                StoredClaimTextLeaf::Client,
            ]
            .into_iter()
            .all(|field| text.position(field).is_some())
            && match self.facts.attribution {
                Some(
                    StoredAttributionIdentity::Minimal | StoredAttributionIdentity::Reduced(_),
                ) => true,
                Some(StoredAttributionIdentity::Complete(_)) => {
                    text.position(StoredClaimTextLeaf::Author).is_some()
                }
                None => false,
            }
    }

    pub(in crate::claims) fn derive_proved_native(
        &self,
        context: &SourceContext<'_>,
        native: &StoredNativeValue<'_>,
        text: &dyn StoredClaimIdentityText<'_>,
        admitted: bool,
    ) -> Result<ControlFlow<(), crate::ClaimId>, ContentProjectionError> {
        if !self.accepts_proved_native_identity(native, text) {
            return Err(ContentProjectionError::UnreportedTypedFailure);
        }
        identity_from_proved_text(
            context,
            text,
            &self.element,
            IdentityAnchor::new(self.anchor.as_ref(), self.omit_anchor),
            &self.facts,
            Some(native),
            admitted,
        )
    }

    pub(in crate::claims) fn derive_proved_name(
        &self,
        context: &SourceContext<'_>,
        text: &dyn StoredClaimIdentityText<'_>,
        admitted: bool,
    ) -> Result<ControlFlow<(), crate::ClaimId>, ContentProjectionError> {
        if !self.accepts_proved_name_identity(text) {
            return Err(ContentProjectionError::UnreportedTypedFailure);
        }
        identity_from_proved_text(
            context,
            text,
            &self.element,
            IdentityAnchor::new(self.anchor.as_ref(), self.omit_anchor),
            &self.facts,
            None,
            admitted,
        )
    }

    pub(super) fn derive(
        &self,
        context: &SourceContext<'_>,
        source: SourceNode<'_>,
        native: Option<&StoredNativeValue<'_>>,
    ) -> Result<ControlFlow<(), crate::ClaimId>, ClaimContentSourceError> {
        Ok(identity_after_validation(
            context,
            source,
            &self.element,
            IdentityAnchor::new(self.anchor.as_ref(), self.omit_anchor),
            Some(self.facts),
            native,
        )?)
    }
}

/// Validates the stored declaration and returns its identity inputs from the semantic scope.
pub(crate) fn read_stored_identity_inputs(
    operation: &ModelOperation<'_, '_, '_, ClaimContentSourceError>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError> {
    let declaration_bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<TypedFailureCapture>>(),
                size_of::<SourceNode<'_>>(),
                size_of::<&ModelOperation<'_, '_, '_, ClaimContentSourceError>>(),
                size_of::<ModelOperation<'_, '_, '_, WireFailure>>(),
                size_of::<std::cell::RefCell<Option<fn(WireFailure) -> ClaimContentSourceError>>>(),
                size_of::<&dyn Fn(&mut dyn FnMut() -> WireFailure)>(),
                size_of::<&mut ModelVisitor<'_>>(),
                size_of::<Result<Projection, WireFailure>>(),
                size_of::<Result<ControlFlow<(), Projection>, WireFailure>>(),
                size_of::<Result<ControlFlow<(), Projection>, ClaimContentSourceError>>(),
                size_of::<Result<ControlFlow<(), Projection>, ClaimContentSourceError>>(),
            ],
        )
    }
    .map_err(stored_projection_failure)?;
    let declaration = operation.with_local_construction(
        declaration_bytes,
        |_| {
            operation.with_child(ClaimContentSourceError::Wire, |child| {
                ClaimContentWire::with_source(child, source, &mut |_| ControlFlow::Continue(()))
                    .map(ControlFlow::Continue)
            })
        },
        stored_projection_failure,
        || ClaimContentSourceError::UnreportedTypedFailure,
    )?;
    if !matches!(declaration, ControlFlow::Continue(Projection::Completed)) {
        return Ok(ControlFlow::Break(()));
    }
    read_stored_identity_inputs_after_declaration(operation, source)
}

pub(crate) fn read_stored_identity_inputs_after_declaration(
    operation: &ModelOperation<'_, '_, '_, ClaimContentSourceError>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError> {
    read_stored_identity_inputs_for_declared_fields(operation, source, None)
}

pub(crate) fn read_stored_identity_inputs_for_declared_fields(
    operation: &ModelOperation<'_, '_, '_, ClaimContentSourceError>,
    source: SourceNode<'_>,
    declared: Option<DeclaredFields<'_>>,
) -> Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError> {
    let context = operation.context();
    if context
        .checkpoint()
        .map_err(stored_projection_failure)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let semantic_bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<TypedFailureCapture>>(),
                size_of::<
                    Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError>,
                >(),
                size_of::<
                    Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError>,
                >(),
                size_of::<(
                    &SourceContext<'_>,
                    SourceNode<'_>,
                    Option<DeclaredFields<'_>>,
                )>(),
            ],
        )
    }
    .map_err(stored_projection_failure)?;
    operation.with_local_construction(
        semantic_bytes,
        |_| {
            validate::<true, _>(context, source, declared, |facts, omit_anchor, declared| {
                let declaration = declared.and_then(|fields| fields.declaration);
                StoredClaimIdentityInputs {
                    element: facts.element,
                    anchor: if omit_anchor { None } else { facts.anchor },
                    facts: IdentityFacts {
                        value: ValueIdentity {
                            kind: facts.value.kind,
                            component: facts.value.component,
                            name_role: declared.and_then(|fields| fields.name_role),
                        },
                        class: facts.class,
                        evidence: declaration.map(|declaration| declaration.evidence),
                        attribution: declaration.and_then(|declaration| declaration.attribution),
                        detail_present: declaration.map(|declaration| declaration.detail_present),
                        dependencies_empty: facts.dependencies.count == 0,
                        decision_present: matches!(facts.decision, DecisionFacts::Present(_)),
                    },
                    omit_anchor,
                    normalizes_type: facts.value.normalized_type.is_some(),
                }
            })
        },
        stored_projection_failure,
        || ClaimContentSourceError::UnreportedTypedFailure,
    )
}

/// Validates native facts with the source authority already established by the reader.
pub(crate) fn read_stored_native_identity_inputs(
    context: &SourceContext<'_>,
    declaration: &StoredClaimDeclaration,
    native: &StoredNativeValue<'_>,
    shares_live_admission: bool,
) -> Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError> {
    if shares_live_admission {
        return read_proved_native_identity_using(
            declaration,
            native,
            |at| super::native_sequence::native_checkpoint(context, at),
            || {
                context
                    .admit_entries(0)
                    .map(ControlFlow::Continue)
                    .map_err(ClaimContentSourceError::from)
            },
            std::convert::identity,
        );
    }
    if context
        .checkpoint()
        .map_err(stored_projection_failure)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let kind = native.kind();
    let read = || -> Result<ControlFlow<()>, ClaimContentSourceError> {
        if checkpoint_proved_source_and_decision(context)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(mut value) =
            read_native_value_scope(context, native, declaration.element, None)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if context
            .checkpoint()
            .map_err(stored_projection_failure)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        validate_assertion(
            declaration.class,
            declaration.element,
            &DecisionFacts::Absent,
            &mut value,
        )?;
        context.admit_entries(0)?;
        Ok(ControlFlow::Continue(()))
    };
    let evaluation = size_of::<Result<ControlFlow<(), ValueScope>, ContentProjectionError>>()
        .max(size_of::<ValueScope>() + size_of::<Result<(), ClaimError>>());
    let bytes = precision_wire_model::checked_workspace_size(
        evaluation as u64,
        &[
            size_of_val(&read),
            size_of::<Option<Result<ControlFlow<()>, ClaimContentSourceError>>>(),
        ],
    )
    .map_err(stored_projection_failure)?;
    if !matches!(
        context.with_local_scratch(bytes, read, stored_projection_failure)?,
        ControlFlow::Continue(ControlFlow::Continue(()))
    ) {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(identity_inputs_from_proved_fields(
        declaration,
        kind,
    )))
}

pub(crate) fn read_proved_native_identity_using<Failure>(
    declaration: &StoredClaimDeclaration,
    native: &StoredNativeValue<'_>,
    mut checkpoint: impl FnMut(Option<SourcePosition>) -> Result<ControlFlow<()>, ProjectionError>,
    admit_empty: impl FnOnce() -> Result<ControlFlow<()>, Failure>,
    map_domain: impl FnOnce(ClaimContentSourceError) -> Failure,
) -> Result<ControlFlow<(), StoredClaimIdentityInputs>, Failure> {
    let kind = native.kind();
    let checked = (|| -> Result<ControlFlow<()>, ClaimContentSourceError> {
        if checkpoint(None)
            .map_err(stored_projection_failure)?
            .is_break()
            || checkpoint_proved_source_and_decision_with(|| checkpoint(None))?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(subject) =
            ProvedNativeSubject::read(&mut checkpoint, native, &declaration.element)
                .map_err(stored_projection_failure)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if checkpoint(None)
            .map_err(stored_projection_failure)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        subject.validate(declaration.element, kind)?;
        Ok(ControlFlow::Continue(()))
    })();
    if checked.map_err(map_domain)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if admit_empty()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(identity_inputs_from_proved_fields(
        declaration,
        kind,
    )))
}

pub(crate) fn read_stored_name_identity_inputs(
    context: &SourceContext<'_>,
    declaration: &StoredClaimDeclaration,
    shares_live_admission: bool,
) -> Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError> {
    if context
        .checkpoint()
        .map_err(stored_projection_failure)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let read = move || -> Result<ControlFlow<()>, ClaimContentSourceError> {
        if checkpoint_proved_source_and_decision(context)?.is_break()
            || context
                .checkpoint()
                .map_err(stored_projection_failure)?
                .is_break()
            || super::dependencies::checkpoint_empty_dependencies(context)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        validate_assertion(
            declaration.class,
            declaration.element,
            &DecisionFacts::Absent,
            &mut ValueScope::checked_name(),
        )?;
        context.admit_entries(0)?;
        Ok(ControlFlow::Continue(()))
    };
    let verdict = if shares_live_admission {
        read()?
    } else {
        super::with_content_scratch(context, stored_name_identity_workspace() as u64, read)?
    };
    Ok(verdict.map_continue(|()| identity_inputs_from_proved_fields(declaration, FactKind::Name)))
}

pub(crate) fn stored_name_identity_workspace() -> usize {
    let semantics = size_of::<ValueScope>() + size_of::<Result<(), ClaimError>>();
    let checkpoint = size_of::<Result<ControlFlow<()>, ClaimContentSourceError>>();
    let reply =
        size_of::<Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError>>();
    semantics.max(checkpoint).max(reply)
        + size_of::<(&SourceContext<'_>, &StoredClaimDeclaration)>()
}

fn identity_inputs_from_proved_fields(
    declaration: &StoredClaimDeclaration,
    kind: FactKind,
) -> StoredClaimIdentityInputs {
    let omit_anchor = declaration
        .anchor
        .is_some_and(|anchor| anchor.matches(declaration.element));
    StoredClaimIdentityInputs {
        element: declaration.element,
        anchor: if omit_anchor {
            None
        } else {
            declaration.anchor
        },
        facts: IdentityFacts {
            value: ValueIdentity {
                kind,
                component: None,
                name_role: declaration.name_role,
            },
            class: declaration.class,
            evidence: Some(declaration.evidence),
            attribution: declaration.attribution,
            detail_present: Some(declaration.detail_present),
            dependencies_empty: true,
            decision_present: false,
        },
        omit_anchor,
        normalizes_type: false,
    }
}

fn checkpoint_proved_source_and_decision(
    context: &SourceContext<'_>,
) -> Result<ControlFlow<()>, ClaimContentSourceError> {
    checkpoint_proved_source_and_decision_with(|| context.checkpoint())
}

fn checkpoint_proved_source_and_decision_with(
    mut checkpoint: impl FnMut() -> Result<ControlFlow<()>, ProjectionError>,
) -> Result<ControlFlow<()>, ClaimContentSourceError> {
    // The fixed class and absent decision enter the original account in source order.
    if checkpoint().map_err(stored_projection_failure)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    checkpoint().map_err(stored_projection_failure)
}

pub(crate) fn stored_native_identity_workspace(native: &StoredNativeValue<'_>) -> usize {
    let subject = ProvedNativeSubject::workspace_bytes(native).max(size_of::<(
        ProvedNativeSubject,
        Result<ControlFlow<()>, ProjectionError>,
    )>());
    let reply =
        size_of::<Result<ControlFlow<(), StoredClaimIdentityInputs>, ClaimContentSourceError>>();
    subject.max(reply)
        + size_of::<(
            &SourceContext<'_>,
            &StoredClaimDeclaration,
            &StoredNativeValue<'_>,
        )>()
}

fn stored_projection_failure(source: ProjectionError) -> ClaimContentSourceError {
    ContentProjectionError::from(source).into()
}

/// Derives typed identity after a surrounding declaration validated every Content field.
pub(super) fn content_identity_after_declaration(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), crate::ClaimId>, ClaimContentSourceError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _frame_memory = context
        .reserve(
            1,
            (std::mem::size_of::<(Element, Option<ImageAnchor>, bool)>()
                + std::mem::size_of::<
                    Result<ControlFlow<(), crate::ClaimId>, ClaimContentSourceError>,
                >()
                + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
        )
        .map_err(ContentProjectionError::from)?;
    let ControlFlow::Continue((element, anchor, omit_anchor)) =
        validate::<false, _>(context, source, None, |facts, omit_anchor, _| {
            (
                facts.element,
                if omit_anchor { None } else { facts.anchor },
                omit_anchor,
            )
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(identity_after_validation(
        context,
        source,
        &element,
        IdentityAnchor::new(anchor.as_ref(), omit_anchor),
        None,
        None,
    )?)
}

/// Normalized members retained by the borrowed record view.
struct ViewNormalization {
    normalized_type: Option<TypeId>,
    omit_anchor: bool,
}

/// Validates fixed semantic facts after the full declaration, with canonical dependencies last.
fn validate<const STORED: bool, Output>(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    declared: Option<DeclaredFields<'_>>,
    result: impl FnOnce(&ContentFacts, bool, Option<DeclaredFields<'_>>) -> Output,
) -> Result<ControlFlow<(), Output>, ClaimContentSourceError> {
    ContentFacts::with_read::<STORED, _, _>(context, source, declared, |mut facts| {
        validate_assertion(
            facts.class,
            facts.element,
            &facts.decision,
            &mut facts.value,
        )?;
        context.admit_entries(facts.dependencies.count as u64)?;
        if let Some(error) = facts.dependencies.order {
            return Err(error.into());
        }
        let omit_anchor = facts
            .anchor
            .is_some_and(|anchor| anchor.matches(facts.element));
        Ok(ControlFlow::Continue(result(&facts, omit_anchor, declared)))
    })
}

fn validate_assertion(
    class: SourceClass,
    element: Element,
    decision: &DecisionFacts,
    value: &mut ValueScope,
) -> Result<(), ClaimError> {
    let member = decision.member();
    if matches!(decision, DecisionFacts::Present(_)) {
        validate_decision_assertion(class, value.kind, value.constraint_only)?;
        if let Some(member) = member {
            validate_decision_member(value.kind, member, value.member_asserted)?;
        }
    }
    if let Some(address) = validate_claim_subject(element, value.kind, member)? {
        if value.kind == FactKind::FunctionBoundaries {
            validate_entry_coverage(address, value.body_covered)?;
        }
        if let Some(error) = value.subject_error.take() {
            return Err(error);
        }
    }
    Ok(())
}

/// Admits the normalized consumer view after semantic validation is complete.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the view is consumed by its delivery"
)]
fn project_normalized(
    context: &SourceContext<'_>,
    wire: &dyn WireValue,
    normalized: ViewNormalization,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &RefCell<Option<ClaimContentSourceError>>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ClaimContentSourceError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let view_memory = context.reserve(
        1,
        NORMALIZED_VIEW_BYTES + std::mem::size_of::<ScratchGrant<'_>>() as u64,
    );
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let _view_memory = view_memory.map_err(ContentProjectionError::from)?;
    let view = NormalizedContent {
        wire,
        context: *context,
        capture,
        normalized_type: normalized.normalized_type,
        omit_anchor: normalized.omit_anchor,
        failure,
    };
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let outcome = visitor(&view);
    if failure.borrow().is_some() {
        return Ok(Projection::Stopped);
    }
    Ok(outcome.into())
}

struct ContentSourceProjection<'scope, 'source, 'account> {
    context: &'scope SourceContext<'account>,
    source: &'scope SourceNode<'source>,
    capture: &'scope TypedFailureCapture,
    failure: RefCell<Option<ClaimContentSourceError>>,
    normalized: Cell<Option<ViewNormalization>>,
}

impl ContentSourceProjection<'_, '_, '_> {
    fn retain_failure(&self, error: ClaimContentSourceError) -> ControlFlow<()> {
        self.capture.retain_failure(
            &self.failure,
            || error,
            |source| ContentProjectionError::from(source).into(),
        );
        ControlFlow::Break(())
    }

    fn validate(&self) -> ControlFlow<()> {
        let normalized =
            validate::<false, _>(self.context, *self.source, None, |facts, omit_anchor, _| {
                ViewNormalization {
                    normalized_type: facts.value.normalized_type,
                    omit_anchor,
                }
            });
        match normalized {
            Ok(ControlFlow::Continue(normalized)) => {
                self.normalized.set(Some(normalized));
                ControlFlow::Continue(())
            }
            Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
            Err(error) => self.retain_failure(error),
        }
    }

    fn deliver(&self, wire: &dyn WireValue, visitor: &mut ModelVisitor<'_>) -> ControlFlow<()> {
        let Some(normalized) = self.normalized.take() else {
            return self.retain_failure(ClaimContentSourceError::UnreportedTypedFailure);
        };
        match project_normalized(
            self.context,
            wire,
            normalized,
            self.capture,
            &self.failure,
            visitor,
        ) {
            Ok(projected) => projected.into(),
            Err(error) => self.retain_failure(error),
        }
    }
}

/// Projects fully validated Content with the owned constructor's normalization.
pub(crate) fn with_content_source(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, ClaimContentSourceError>,
    source: SourceNode<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ClaimContentSourceError> {
    let context = operation.context();
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let frame_memory = context.reserve(
        1,
        (std::mem::size_of::<ContentSourceProjection<'_, '_, '_>>()
            + std::mem::size_of::<precision_wire_model::TypedFailureCapture>()
            + size_of::<Result<ControlFlow<(), ViewNormalization>, ClaimContentSourceError>>()
                .max(size_of::<Result<Projection, ClaimContentSourceError>>())
            + size_of::<&ContentSourceProjection<'_, '_, '_>>()
            + size_of::<(&ContentSourceProjection<'_, '_, '_>, &mut ModelVisitor<'_>)>()
            + std::mem::size_of::<
                Result<
                    Projection,
                    precision_wire_model::TypedFailureBoundaryError<ClaimContentSourceError>,
                >,
            >()
            + std::mem::size_of::<Result<Projection, <ClaimContentWire as SourceModel>::Error>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    );
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let frame_memory = frame_memory.map_err(ContentProjectionError::from)?;
    // TODO: Admit child mapping, operation view and returned-result custody before construction.
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        let projection = ContentSourceProjection {
            context,
            source: &source,
            capture,
            failure: RefCell::new(None),
            normalized: Cell::new(None),
        };
        let outcome = operation.with_child(ClaimContentSourceError::Wire, |child| {
            ClaimContentWire::with_source_before_delivery(
                child,
                source,
                Some(&mut || projection.validate()),
                &mut |wire| projection.deliver(wire, visitor),
            )
            .map(ControlFlow::Continue)
        });
        if let Some(error) = projection.failure.into_inner() {
            return Err(error);
        }
        outcome.map(|outcome| match outcome {
            ControlFlow::Continue(projected) => projected,
            ControlFlow::Break(()) => Projection::Stopped,
        })
    })
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            ClaimContentSourceError::UnreportedTypedFailure
        }
    });
    let outcome = match outcome {
        Err(source) => operation.fail(source).map(|_| Projection::Stopped),
        outcome => outcome,
    };
    drop(frame_memory);
    if outcome.is_ok()
        && precision_wire_model::projection_checkpoint()
            .map_err(ContentProjectionError::from)?
            .is_break()
    {
        return Ok(Projection::Stopped);
    }
    outcome
}
