use std::ops::ControlFlow;

use precision_types::{FieldIndex, IntegerValue};
use precision_wire_model::{
    Projection, ProjectionVisitError, ScratchGrant, SourceContext, SourceNode, SourceShape,
    SourceShapeError, WireNode, try_project,
};

use crate::{DataTypeAssertion, claims::IdHasher, value::DataTypeAssertionScope};

use super::super::{
    error::ContentProjectionError,
    field::{read_field, with_model_field, with_prepared_content_failure},
    value_scope::read_type_scope,
};
use super::{
    integer::IntegerIdentity,
    text::{hash_text, with_text},
};

/// Hashes every validated type assertion through its shared typed field encoder.
pub(super) fn append_data_type(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    hasher: &mut IdHasher,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<DataTypeAssertionScope>()
            + std::mem::size_of::<Result<ControlFlow<()>, ContentProjectionError>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let ControlFlow::Continue(scope) = read_type_scope(context, source)? else {
        return Ok(ControlFlow::Break(()));
    };
    match scope {
        DataTypeAssertionScope::ObservedInteger => append_integer(context, source, None, hasher),
        DataTypeAssertionScope::FieldObservedInteger(index) => {
            append_integer(context, source, Some(index), hasher)
        }
        DataTypeAssertionScope::FieldName(index) => with_text(context, source, "name", 1, |name| {
            hash_text(context, "name", name, |name| {
                hasher.field_name_from(index, name)
            })
        }),
        DataTypeAssertionScope::Type => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "type_id", 0)?
                .map_continue(|type_id| DataTypeAssertion::Type { type_id }))
        }),
        DataTypeAssertionScope::Shape => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "shape", 0)?
                .map_continue(|shape| DataTypeAssertion::Shape { shape }))
        }),
        DataTypeAssertionScope::Size => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "bits", 0)?
                .map_continue(|bits| DataTypeAssertion::Size { bits }))
        }),
        DataTypeAssertionScope::MinimumSize => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "bits", 0)?
                .map_continue(|bits| DataTypeAssertion::MinimumSize { bits }))
        }),
        DataTypeAssertionScope::FieldPresence(index) => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "presence", 1)?
                .map_continue(|presence| DataTypeAssertion::FieldPresence { index, presence }))
        }),
        DataTypeAssertionScope::FieldType(index) => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "type_id", 1)?
                .map_continue(|type_id| DataTypeAssertion::FieldType { index, type_id }))
        }),
        DataTypeAssertionScope::FieldOffset(index) => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "bits", 1)?
                .map_continue(|bits| DataTypeAssertion::FieldOffset { index, bits }))
        }),
        DataTypeAssertionScope::FieldSize(index) => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "bits", 1)?
                .map_continue(|bits| DataTypeAssertion::FieldSize { index, bits }))
        }),
        DataTypeAssertionScope::FieldMinimumSize(index) => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "bits", 1)?
                .map_continue(|bits| DataTypeAssertion::FieldMinimumSize { index, bits }))
        }),
        DataTypeAssertionScope::Prototype {
            normalized_type: Some(type_id),
            ..
        } => append_fixed(context, hasher, || {
            Ok(ControlFlow::Continue(DataTypeAssertion::Type { type_id }))
        }),
        DataTypeAssertionScope::Prototype {
            normalized_type: None,
            ..
        } => append_fixed(context, hasher, || {
            Ok(read_field(context, source, "assertion", 0)?
                .map_continue(|assertion| DataTypeAssertion::Prototype { assertion }))
        }),
    }
}

fn append_fixed(
    context: &SourceContext<'_>,
    hasher: &mut IdHasher,
    make: impl FnOnce() -> Result<ControlFlow<(), DataTypeAssertion>, ContentProjectionError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _value_memory = context.reserve(
        1,
        (std::mem::size_of::<DataTypeAssertion>() + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let temporary_memory = context.reserve(
        1,
        (std::mem::size_of::<Result<ControlFlow<(), DataTypeAssertion>, ContentProjectionError>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let ControlFlow::Continue(assertion) = make()? else {
        return Ok(ControlFlow::Break(()));
    };
    drop(temporary_memory);
    hasher.data_type(&assertion);
    Ok(ControlFlow::Continue(()))
}

fn append_integer(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    index: Option<FieldIndex>,
    hasher: &mut IdHasher,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    let position = usize::from(index.is_some());
    let projected = with_model_field::<IntegerValue>(context, source, "value", position, |wire| {
        let projected = try_project(wire, &mut |node| {
            let WireNode::Sequence(sequence) = node else {
                return Err(ContentProjectionError::Shape(SourceShapeError::Mismatch {
                    expected: SourceShape::Sequence,
                    found: wire_shape(node),
                }));
            };
            let ControlFlow::Continue(integer) = with_prepared_content_failure(
                context,
                "value",
                |_| precision_wire_model::SourceFailureClass::Unknown,
                super::integer_error::IntegerIdentityError::visit_diagnostics,
                || IntegerIdentity::new(context, sequence),
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            with_prepared_content_failure(
                context,
                "value",
                |_| precision_wire_model::SourceFailureClass::Unknown,
                super::integer_error::IntegerIdentityError::visit_diagnostics,
                || hasher.observed_integer_from(index, integer),
            )
        })
        .map_err(|error| match error {
            ProjectionVisitError::Visitor { source } => source,
            ProjectionVisitError::Projection { source } => {
                ContentProjectionError::FieldProjection {
                    field: "value",
                    source,
                }
            }
        })?;
        if projected == Projection::Stopped {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(()))
    })?;
    if projected == Projection::Stopped {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(()))
}

fn wire_shape(node: WireNode<'_>) -> SourceShape {
    match node {
        WireNode::Null => SourceShape::Null,
        WireNode::Boolean(_) => SourceShape::Boolean,
        WireNode::Signed(_)
        | WireNode::Unsigned(_)
        | WireNode::Signed128(_)
        | WireNode::Unsigned128(_)
        | WireNode::Float32(_)
        | WireNode::Float64(_) => SourceShape::Number,
        WireNode::Text(_) => SourceShape::Text,
        WireNode::Sequence(_) => SourceShape::Sequence,
        WireNode::Object(_) => SourceShape::Object,
    }
}
