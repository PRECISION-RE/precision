use std::ops::ControlFlow;

use precision_binary_model::{StageAddress, StageRange};
use precision_types::{FieldIndex, TypeId};
use precision_wire_model::{
    Projection, ProjectionError, SourceContext, SourceNode, SourcePosition, SourceShape,
    SourceShapeError,
};

use crate::claims::claim_validation::{ClaimTargetStage, validate_claim_subject};
use crate::claims::error::ClaimError;
use crate::claims::identity_elements::IdentityElements;
use crate::value::{ConventionAssertionScope, DataTypeAssertionScope};
use crate::{
    ConflictMember, Element, FactComponent, FactKind, PrototypeAssertion, ReferenceAssertion,
    SetExtent, SwitchLayout,
};

use super::error::ContentProjectionError;
use super::field::{read_field, visit_models, with_field_result};
use super::native_sequence::StoredNativeSequence;
use super::native_value::StoredNativeValue;

/// Fixed assertion identity and deferred subject/member validity facts.
#[derive(Debug)]
pub(super) struct ValueScope {
    pub(super) kind: FactKind,
    pub(super) component: Option<FactComponent>,
    pub(super) constraint_only: bool,
    pub(super) normalized_type: Option<TypeId>,
    pub(super) member_asserted: bool,
    pub(super) body_covered: bool,
    pub(super) subject_error: Option<ClaimError>,
}

impl ValueScope {
    /// The exact named declaration has no component-specific or deferred subject checks.
    pub(super) const fn checked_name() -> Self {
        Self::new(FactKind::Name)
    }

    const fn new(kind: FactKind) -> Self {
        Self {
            kind,
            component: None,
            constraint_only: false,
            normalized_type: None,
            member_asserted: false,
            body_covered: false,
            subject_error: None,
        }
    }

    fn observe_reference(
        &mut self,
        assertion: ReferenceAssertion,
        address: Option<StageAddress>,
        member: Option<ConflictMember>,
    ) {
        let reference = assertion.reference();
        self.member_asserted = matches!(member, Some(ConflictMember::CrossReference { reference: candidate }) if candidate == reference);
        if let Some(address) = address {
            self.subject_error = ClaimTargetStage::Reference
                .validate(address, reference.target())
                .err();
        }
    }

    fn requested_target(&self, member: Option<ConflictMember>) -> Option<StageAddress> {
        match (self.kind, member) {
            (FactKind::CallTargets, Some(ConflictMember::CallTarget { target }))
            | (FactKind::SwitchTargets, Some(ConflictMember::SwitchTarget { target })) => {
                Some(target)
            }
            _ => None,
        }
    }

    fn observe_target(&mut self, address: Option<StageAddress>, target: StageAddress) {
        if self.subject_error.is_none()
            && let Some(address) = address
        {
            let relation = if self.kind == FactKind::CallTargets {
                ClaimTargetStage::Call
            } else {
                ClaimTargetStage::Switch
            };
            self.subject_error = relation.validate(address, target).err();
        }
    }

    fn observe_body_range(&mut self, entry: Option<StageAddress>, range: StageRange) {
        self.body_covered |= entry.is_some_and(|entry| range.contains(entry));
    }
}

/// Uses the same claim rules with values proved by the exact stored field.
pub(super) fn read_native_value_scope(
    context: &SourceContext<'_>,
    value: &StoredNativeValue<'_>,
    element: Element,
    member: Option<ConflictMember>,
) -> Result<ControlFlow<(), ValueScope>, ContentProjectionError> {
    if context.checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut scope = ValueScope::new(value.kind());
    let address = element.address();
    match value {
        StoredNativeValue::Return(_) | StoredNativeValue::PlainComment(..) => {}
        StoredNativeValue::Reference(assertion) => {
            scope.observe_reference(*assertion, address, member);
        }
        StoredNativeValue::CallTargets(extent, targets)
        | StoredNativeValue::SwitchTargets(extent, targets) => {
            let requested = scope.requested_target(member);
            let mut explicit = false;
            let outcome = targets.under(context).visit_elements(&mut |target| {
                explicit |= requested == Some(target);
                scope.observe_target(address, target);
            })?;
            if outcome.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            scope.member_asserted = extent.membership(explicit).is_some();
        }
        StoredNativeValue::Body(ranges) => {
            let outcome = ranges.under(context).visit_elements(&mut |range| {
                scope.observe_body_range(address, range);
            })?;
            if outcome.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
    }
    Ok(ControlFlow::Continue(scope))
}

/// Deferred subject evidence for a proved native assertion without a decision.
pub(super) enum ProvedNativeSubject {
    SubjectOnly,
    Target(ClaimTargetStage, StageAddress),
    Body { covered: bool },
}

impl ProvedNativeSubject {
    pub(super) fn workspace_bytes(native: &StoredNativeValue<'_>) -> usize {
        let sequence = match native {
            StoredNativeValue::CallTargets(..) | StoredNativeValue::SwitchTargets(..) => {
                StoredNativeSequence::<StageAddress>::cursor_bytes()
                    + size_of::<(Option<StageAddress>, Option<StageAddress>)>()
                    + size_of::<(&Option<StageAddress>, &mut Option<StageAddress>)>()
            }
            StoredNativeValue::Body(_) => {
                StoredNativeSequence::<StageRange>::cursor_bytes()
                    + size_of::<(Option<StageAddress>, bool)>()
                    + size_of::<(&Option<StageAddress>, &mut bool)>()
            }
            StoredNativeValue::Return(_)
            | StoredNativeValue::Reference(_)
            | StoredNativeValue::PlainComment(..) => 0,
        };
        sequence.max(size_of::<Result<ControlFlow<(), Self>, ProjectionError>>())
    }

    /// Reads this assertion at its original locations. The caller admits its cursor and reply.
    pub(super) fn read(
        checkpoint: &mut impl FnMut(Option<SourcePosition>) -> Result<ControlFlow<()>, ProjectionError>,
        native: &StoredNativeValue<'_>,
        element: &Element,
    ) -> Result<ControlFlow<(), Self>, ProjectionError> {
        if checkpoint(None)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let address = element.address();
        let subject = match native {
            StoredNativeValue::Return(_) | StoredNativeValue::PlainComment(..) => Self::SubjectOnly,
            StoredNativeValue::Reference(assertion) => {
                Self::Target(ClaimTargetStage::Reference, assertion.reference().target())
            }
            StoredNativeValue::CallTargets(_, targets)
            | StoredNativeValue::SwitchTargets(_, targets) => {
                let mut mismatch = None;
                if targets
                    .walk(checkpoint, &mut |target| {
                        if mismatch.is_none()
                            && address.is_some_and(|address| address.stage() != target.stage())
                        {
                            mismatch = Some(target);
                        }
                    })?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                match mismatch {
                    Some(target) if matches!(native, StoredNativeValue::CallTargets(..)) => {
                        Self::Target(ClaimTargetStage::Call, target)
                    }
                    Some(target) => Self::Target(ClaimTargetStage::Switch, target),
                    None => Self::SubjectOnly,
                }
            }
            StoredNativeValue::Body(ranges) => {
                let mut covered = false;
                if ranges
                    .walk(checkpoint, &mut |range| {
                        covered |= address.is_some_and(|address| range.contains(address));
                    })?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                Self::Body { covered }
            }
        };
        Ok(ControlFlow::Continue(subject))
    }

    pub(super) fn validate(self, element: Element, kind: FactKind) -> Result<(), ClaimError> {
        let Some(address) = validate_claim_subject(element, kind, None)? else {
            return Ok(());
        };
        match self {
            Self::SubjectOnly => Ok(()),
            Self::Target(relation, target) => relation.validate(address, target),
            Self::Body { covered } => Ok(crate::value::validate_entry_coverage(address, covered)?),
        }
    }
}

/// Projects fixed semantics after the complete `FactValue` model has validated its source.
pub(super) fn read_value_scope(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    element: Element,
    member: Option<ConflictMember>,
) -> Result<ControlFlow<(), ValueScope>, ContentProjectionError> {
    let ControlFlow::Continue(kind) = read_value_kind(context, source)? else {
        return Ok(ControlFlow::Break(()));
    };
    let mut scope = ValueScope::new(kind);
    match kind {
        FactKind::DataType => {
            let ControlFlow::Continue(property) =
                with_field_result(context, source, "assertion", 0, |assertion| {
                    read_type_scope(context, assertion)
                })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            scope.constraint_only = property.is_constraint_only();
            scope.normalized_type = property.normalized_type();
            scope.component = property.fact_component();
        }
        FactKind::CallTargets | FactKind::SwitchTargets => {
            let outcome = with_field_result(context, source, "targets", 0, |targets| {
                read_targets(context, targets, element.address(), member, &mut scope)
            })?;
            if outcome.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        FactKind::CrossReferences => {
            let ControlFlow::Continue(assertion): ControlFlow<(), ReferenceAssertion> =
                read_field(context, source, "assertion", 0)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            scope.observe_reference(assertion, element.address(), member);
        }
        FactKind::SwitchLayout => {
            let ControlFlow::Continue(layout): ControlFlow<(), SwitchLayout> =
                read_field(context, source, "layout", 0)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if let Some(address) = element.address() {
                scope.subject_error = layout
                    .validate_dispatch(address)
                    .err()
                    .map(ClaimError::from);
            }
        }
        FactKind::FunctionBoundaries => {
            let outcome = with_field_result(context, source, "body", 0, |body| {
                with_field_result(
                    context,
                    body,
                    "ranges",
                    0,
                    |ranges| -> Result<_, ContentProjectionError> {
                        let outcome =
                            visit_models::<StageRange>(context, ranges, "ranges", &mut |range| {
                                scope.observe_body_range(element.address(), range);
                                Ok(ControlFlow::Continue(()))
                            })?;
                        Ok(match outcome {
                            Projection::Completed => ControlFlow::Continue(()),
                            Projection::Stopped => ControlFlow::Break(()),
                        })
                    },
                )
            })?;
            if outcome.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        FactKind::Name
        | FactKind::Comment
        | FactKind::NoReturn
        | FactKind::Prototype
        | FactKind::CallingConvention => {}
    }
    Ok(ControlFlow::Continue(scope))
}

/// Declared fact kind shared by semantic and typed identity consumers.
pub(super) fn read_value_kind(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), FactKind>, ContentProjectionError> {
    with_field_result(context, source, "kind", 0, |node| {
        let SourceNode::Text(text) = node else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: node.shape(),
            }
            .into());
        };
        for kind in FactKind::ALL {
            match text.try_equals_in(kind.name(), context)? {
                ControlFlow::Continue(true) => return Ok(ControlFlow::Continue(kind)),
                ControlFlow::Continue(false) => {}
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            }
        }
        Err(ContentProjectionError::Discriminator {
            field: "kind",
            decoded_bytes: text.utf8_len(),
        })
    })
}

fn read_targets(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    address: Option<StageAddress>,
    member: Option<ConflictMember>,
    scope: &mut ValueScope,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    let ControlFlow::Continue(extent): ControlFlow<(), SetExtent> =
        read_field(context, source, "extent", 1)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let requested = scope.requested_target(member);
    let mut explicit = false;
    let outcome = with_field_result(
        context,
        source,
        "members",
        0,
        |members| -> Result<_, ContentProjectionError> {
            let outcome =
                visit_models::<StageAddress>(context, members, "members", &mut |target| {
                    explicit |= requested == Some(target);
                    scope.observe_target(address, target);
                    Ok(ControlFlow::Continue(()))
                })?;
            Ok(match outcome {
                Projection::Completed => ControlFlow::Continue(()),
                Projection::Stopped => ControlFlow::Break(()),
            })
        },
    )?;
    if outcome.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    scope.member_asserted = extent.membership(explicit).is_some();
    Ok(ControlFlow::Continue(()))
}

/// Fixed type property shared by semantic and identity consumers.
pub(super) fn read_type_scope(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), DataTypeAssertionScope>, ContentProjectionError> {
    with_field_result(context, source, "component", 0, |node| {
        let SourceNode::Text(tag) = node else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: node.shape(),
            }
            .into());
        };
        macro_rules! matches_tag {
            ($name:literal) => {
                match tag.try_equals_in($name, context)? {
                    ControlFlow::Continue(matches) => matches,
                    ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                }
            };
        }
        if matches_tag!("type") {
            return Ok(ControlFlow::Continue(DataTypeAssertionScope::Type));
        }
        if matches_tag!("observed_integer") {
            return Ok(ControlFlow::Continue(
                DataTypeAssertionScope::ObservedInteger,
            ));
        }
        if matches_tag!("shape") {
            return Ok(ControlFlow::Continue(DataTypeAssertionScope::Shape));
        }
        if matches_tag!("size") {
            return Ok(ControlFlow::Continue(DataTypeAssertionScope::Size));
        }
        if matches_tag!("minimum_size") {
            return Ok(ControlFlow::Continue(DataTypeAssertionScope::MinimumSize));
        }
        if matches_tag!("prototype") {
            let ControlFlow::Continue(assertion): ControlFlow<(), PrototypeAssertion> =
                read_field(context, source, "assertion", 0)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            return Ok(ControlFlow::Continue(DataTypeAssertionScope::prototype(
                &assertion,
            )));
        }
        let property: fn(FieldIndex) -> DataTypeAssertionScope =
            if matches_tag!("field_observed_integer") {
                DataTypeAssertionScope::FieldObservedInteger
            } else if matches_tag!("field_presence") {
                DataTypeAssertionScope::FieldPresence
            } else if matches_tag!("field_name") {
                DataTypeAssertionScope::FieldName
            } else if matches_tag!("field_type") {
                DataTypeAssertionScope::FieldType
            } else if matches_tag!("field_offset") {
                DataTypeAssertionScope::FieldOffset
            } else if matches_tag!("field_size") {
                DataTypeAssertionScope::FieldSize
            } else if matches_tag!("field_minimum_size") {
                DataTypeAssertionScope::FieldMinimumSize
            } else {
                return Err(ContentProjectionError::Discriminator {
                    field: "component",
                    decoded_bytes: tag.utf8_len(),
                });
            };
        Ok(read_field(context, source, "index", 0)?.map_continue(property))
    })
}

/// Fixed convention property without constructing its label or storage pieces.
pub(super) fn read_convention_scope(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), ConventionAssertionScope>, ContentProjectionError> {
    with_field_result(context, source, "component", 0, |node| {
        let SourceNode::Text(tag) = node else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: node.shape(),
            }
            .into());
        };
        macro_rules! matches_tag {
            ($name:literal) => {
                match tag.try_equals_in($name, context)? {
                    ControlFlow::Continue(matches) => matches,
                    ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
                }
            };
        }
        if matches_tag!("label") {
            Ok(ControlFlow::Continue(ConventionAssertionScope::Label))
        } else if matches_tag!("stack_cleanup") {
            Ok(ControlFlow::Continue(
                ConventionAssertionScope::StackCleanup,
            ))
        } else if matches_tag!("parameter_location") {
            Ok(read_field(context, source, "index", 0)?
                .map_continue(ConventionAssertionScope::ParameterLocation))
        } else if matches_tag!("return_location") {
            Ok(read_field(context, source, "index", 0)?
                .map_continue(ConventionAssertionScope::ReturnLocation))
        } else {
            Err(ContentProjectionError::Discriminator {
                field: "component",
                decoded_bytes: tag.utf8_len(),
            })
        }
    })
}
