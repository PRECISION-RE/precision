use std::ops::ControlFlow;

use precision_types::TypeId;
use precision_wire_model::{
    ModelOperation, SourceConstruction, SourceContext, SourceModel, SourceNode,
};

use crate::{
    AddressElement, ConflictMember, Element, ImageAnchor, NameRole, SourceClass,
    StoredClaimDeclaration, StoredNativeValue,
};

use super::decision_facts::DecisionFacts;
use super::dependencies::{Dependencies, read_dependencies};
use super::error::ContentProjectionError;
use super::field::{
    read_field, read_optional_field, with_field_result, with_optional_field,
    with_prepared_content_failure,
};
use super::value_scope::{ValueScope, read_native_value_scope, read_value_scope};
use super::{
    content_fields::{
        ANCHOR_POSITION, DECISION_POSITION, DEPENDENCIES_POSITION, ELEMENT_POSITION,
        SOURCE_POSITION, VALUE_POSITION,
    },
    decision_fields, with_content_scratch,
};

/// Checked fields borrowed from the exact stored declaration.
#[derive(Clone, Copy)]
pub(in crate::claims) struct DeclaredFields<'a> {
    pub(in crate::claims) element: &'a Element,
    /// A reference to `None` represents a checked absent anchor.
    pub(in crate::claims) anchor: Option<&'a Option<ImageAnchor>>,
    /// The role of a checked named value, when the entire Name has been validated.
    pub(in crate::claims) name_role: Option<NameRole>,
    pub(in crate::claims) declaration: Option<&'a StoredClaimDeclaration>,
    /// Native value checked at its exact occurrence by the stored format.
    pub(in crate::claims) native: Option<&'a StoredNativeValue<'a>>,
}

impl<'a> DeclaredFields<'a> {
    pub(in crate::claims) fn from_declaration(
        declaration: &'a StoredClaimDeclaration,
        native: Option<&'a StoredNativeValue<'a>>,
    ) -> Self {
        Self {
            element: &declaration.element,
            anchor: Some(&declaration.anchor),
            name_role: declaration.name_role,
            declaration: Some(declaration),
            native,
        }
    }
}

/// Reads the already validated subject in its selected immutable form.
pub(super) fn read_stored_element(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), Element>, ContentProjectionError> {
    with_field_result(context, source, "element", ELEMENT_POSITION, |subject| {
        type AddressFailure = <AddressElement as SourceModel>::Error;
        if matches!(subject, SourceNode::Object(_)) {
            match read_optional_field::<TypeId>(context, subject, "type_id", 0)? {
                ControlFlow::Continue(Some(type_id)) => {
                    return Ok(ControlFlow::Continue(Element::Type { type_id }));
                }
                ControlFlow::Continue(None) => {}
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            }
        }
        let bytes = const {
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<ModelOperation<'_, '_, '_, AddressFailure>>(),
                    size_of::<ModelOperation<'_, '_, '_, ContentProjectionError>>(),
                    size_of::<Option<precision_wire_model::TypedFailureCapture>>(),
                    size_of::<Result<ControlFlow<(), AddressElement>, AddressFailure>>(),
                    size_of::<Result<ControlFlow<(), AddressElement>, ContentProjectionError>>(),
                    size_of::<Result<ControlFlow<(), Element>, ContentProjectionError>>(),
                ],
            )
        }?;
        ModelOperation::raw(context).with_local_construction(
            bytes,
            |_| {
                with_prepared_content_failure(
                    context,
                    "element",
                    AddressElement::classify_source_failure,
                    AddressElement::visit_source_failure_diagnostics,
                    || AddressElement::construct_direct(&ModelOperation::raw(context), subject),
                )
                .map(|value| value.map_continue(Element::Address))
            },
            ContentProjectionError::from,
            || ContentProjectionError::UnreportedTypedFailure,
        )
    })
}

/// Fixed semantic facts retained together until Content validation completes.
pub(super) struct ContentFacts {
    pub(super) element: Element,
    pub(super) class: SourceClass,
    pub(super) decision: DecisionFacts,
    pub(super) value: ValueScope,
    pub(super) anchor: Option<ImageAnchor>,
    pub(super) dependencies: Dependencies,
}

type FieldResult<T> = Result<ControlFlow<(), T>, ContentProjectionError>;

impl ContentFacts {
    /// Reads and consumes the facts within one admitted semantic scope.
    pub(super) fn with_read<const STORED: bool, Output, Failure>(
        context: &SourceContext<'_>,
        source: SourceNode<'_>,
        declared: Option<DeclaredFields<'_>>,
        consume: impl FnOnce(Self) -> Result<ControlFlow<(), Output>, Failure>,
    ) -> Result<ControlFlow<(), Output>, Failure>
    where
        Failure: From<ContentProjectionError>,
    {
        // One field result overlaps the facts already read. The final consumer
        // takes the completed facts directly, without an intermediate result.
        let facts_bytes = size_of::<Self>()
            .max(size_of::<FieldResult<Element>>())
            .max(size_of::<(Element, FieldResult<SourceClass>)>())
            .max(size_of::<(
                Element,
                SourceClass,
                FieldResult<Option<DecisionFacts>>,
            )>())
            .max(size_of::<(
                Element,
                SourceClass,
                DecisionFacts,
                FieldResult<ValueScope>,
            )>())
            .max(size_of::<(
                Element,
                SourceClass,
                DecisionFacts,
                ValueScope,
                FieldResult<Option<ImageAnchor>>,
            )>())
            .max(size_of::<(
                Element,
                SourceClass,
                DecisionFacts,
                ValueScope,
                Option<ImageAnchor>,
                FieldResult<Dependencies>,
            )>());
        let bytes = precision_wire_model::checked_workspace_size(
            facts_bytes as u64,
            &[size_of::<Option<DeclaredFields<'_>>>()],
        )
        .map_err(ContentProjectionError::from)?;
        with_content_scratch(context, bytes, || {
            Self::read_and_consume::<STORED, _, _>(context, source, declared, consume)
        })
    }

    fn read_and_consume<const STORED: bool, Output, Failure>(
        context: &SourceContext<'_>,
        source: SourceNode<'_>,
        declared: Option<DeclaredFields<'_>>,
        consume: impl FnOnce(Self) -> Result<ControlFlow<(), Output>, Failure>,
    ) -> Result<ControlFlow<(), Output>, Failure>
    where
        Failure: From<ContentProjectionError>,
    {
        let element = if let Some(fields) = declared {
            *fields.element
        } else if STORED {
            let ControlFlow::Continue(element) = read_stored_element(context, source)? else {
                return Ok(ControlFlow::Break(()));
            };
            element
        } else {
            let ControlFlow::Continue(element) =
                read_field(context, source, "element", ELEMENT_POSITION)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            element
        };
        let class = if let Some(declaration) = declared.and_then(|fields| fields.declaration) {
            if context
                .checkpoint()
                .map_err(ContentProjectionError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            declaration.class
        } else {
            let ControlFlow::Continue(class) =
                read_field(context, source, "source", SOURCE_POSITION)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            class
        };
        let absent = declared
            .and_then(|fields| fields.declaration)
            .is_some_and(|declaration| !declaration.decision_present);
        let ControlFlow::Continue(decision) = read_decision(context, source, absent)? else {
            return Ok(ControlFlow::Break(()));
        };
        let value = if declared.and_then(|fields| fields.name_role).is_some() {
            if context
                .checkpoint()
                .map_err(ContentProjectionError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            ValueScope::checked_name()
        } else if let Some(native) = declared.and_then(|fields| fields.native) {
            let ControlFlow::Continue(value) =
                read_native_value_scope(context, native, element, decision.member())?
            else {
                return Ok(ControlFlow::Break(()));
            };
            value
        } else {
            let ControlFlow::Continue(value) =
                with_field_result(context, source, "value", VALUE_POSITION, |value| {
                    read_value_scope(context, value, element, decision.member())
                })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            value
        };
        let anchor = if let Some(anchor) = declared.and_then(|fields| fields.anchor) {
            *anchor
        } else {
            let ControlFlow::Continue(anchor) =
                read_optional_field(context, source, "anchor", ANCHOR_POSITION)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            anchor
        };
        let ControlFlow::Continue(dependencies) = read_dependencies(
            context,
            source,
            DEPENDENCIES_POSITION,
            declared
                .and_then(|fields| fields.declaration)
                .is_some_and(|declaration| declaration.dependencies_empty),
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        consume(Self {
            element,
            class,
            decision,
            value,
            anchor,
            dependencies,
        })
    }
}

/// Reads the decision of a content; `absent` says that its declaration carries none.
fn read_decision(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    absent: bool,
) -> Result<ControlFlow<(), DecisionFacts>, ContentProjectionError> {
    if absent {
        if context
            .checkpoint()
            .map_err(ContentProjectionError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        return Ok(ControlFlow::Continue(DecisionFacts::Absent));
    }
    let ControlFlow::Continue(decision) =
        with_optional_field(context, source, "decision", DECISION_POSITION, |decision| {
            read_optional_field::<ConflictMember>(
                context,
                decision,
                "member",
                decision_fields::MEMBER_POSITION,
            )
            .map(|value| value.map_continue(DecisionFacts::Present))
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(
        decision.unwrap_or(DecisionFacts::Absent),
    ))
}
