#![expect(
    clippy::similar_names,
    reason = "`content` names the claim content and `context` the source context"
)]

use std::ops::ControlFlow;

use precision_binary_model::{StageAddress, StageRange};
use precision_wire_model::{
    ScratchGrant, SourceContext, SourceNode, SourceObject, WireText, checked_workspace_size,
    projection_checkpoint,
};

use crate::{
    FactKind, NameRole, PrototypeAssertion, ReferenceAssertion, ReturnBehavior, SetExtent,
    StoredNativeValue, SwitchLayout, claims::IdHasher,
};

use super::super::{
    error::ContentProjectionError,
    field::{consume_fixed_field, read_field, read_stored_direct_field, with_field_result},
    native_sequence::native_checkpoint,
    value_scope::read_value_kind,
};
use super::{
    convention::append_convention,
    data_type::append_data_type,
    elements::SourceIdentityElements,
    member_replay::{replay_member, replay_text_member},
    text::{consume_text_node, hash_text, with_text},
};

/// Appends the exact typed representation of a native stored value.
pub(super) fn append_native_value(
    context: &SourceContext<'_>,
    value: &StoredNativeValue<'_>,
    hasher: &mut IdHasher,
    admitted: bool,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if admitted {
        return append_admitted_native_value(value, hasher, |at| native_checkpoint(context, at))
            .map_err(Into::into);
    }
    if context.checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    match value {
        StoredNativeValue::Return(behavior) => hasher.text(behavior.name()),
        StoredNativeValue::Reference(assertion) => hasher.reference_assertion(assertion),
        StoredNativeValue::PlainComment(position, text) => {
            if context.checkpoint_at(*position)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if hash_text(context, "text", WireText::Utf8(text), |text| {
                hasher.text_from(text)
            })?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            return Ok(context.checkpoint_at(*position)?);
        }
        StoredNativeValue::CallTargets(extent, targets)
        | StoredNativeValue::SwitchTargets(extent, targets) => {
            return hasher.targets_from(*extent, targets.under(context));
        }
        StoredNativeValue::Body(ranges) => {
            return hasher.elements_from(ranges.under(context), IdHasher::stage_range);
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Appends a checked native value inside its caller's original scratch grant.
pub(super) fn append_admitted_native_value(
    value: &StoredNativeValue<'_>,
    hasher: &mut IdHasher,
    check: impl Fn(
        Option<precision_wire_model::SourcePosition>,
    ) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError>,
) -> Result<ControlFlow<()>, precision_wire_model::ProjectionError> {
    if check(None)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    match value {
        StoredNativeValue::Return(behavior) => hasher.text(behavior.name()),
        StoredNativeValue::Reference(assertion) => hasher.reference_assertion(assertion),
        StoredNativeValue::PlainComment(position, text) => {
            if check(Some(*position))?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            hasher.text(text);
            return check(Some(*position));
        }
        StoredNativeValue::CallTargets(extent, targets)
        | StoredNativeValue::SwitchTargets(extent, targets) => {
            hasher.target_extent(*extent);
            return targets.append_admitted(hasher, IdHasher::stage_address, &check);
        }
        StoredNativeValue::Body(ranges) => {
            return ranges.append_admitted(hasher, IdHasher::stage_range, &check);
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Typed payloads of every fully validated `FactValue` source variant.
pub(super) fn append_value(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    hasher: &mut IdHasher,
    stable_fields: bool,
    checked_kind: Option<FactKind>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<FactKind>()
            + std::mem::size_of::<bool>()
            + std::mem::size_of::<Option<FactKind>>()
            + std::mem::size_of::<Result<ControlFlow<()>, ContentProjectionError>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let kind = if let Some(kind) = checked_kind {
        if context.checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        kind
    } else {
        let ControlFlow::Continue(kind) = read_value_kind(context, source)? else {
            return Ok(ControlFlow::Break(()));
        };
        kind
    };
    match kind {
        FactKind::DataType => with_field_result(context, source, "assertion", 0, |assertion| {
            append_data_type(context, assertion, hasher)
        }),
        FactKind::CallingConvention => {
            with_field_result(context, source, "assertion", 0, |assertion| {
                append_convention(context, assertion, hasher)
            })
        }
        FactKind::Prototype => {
            let _assertion_memory = context.reserve(
                1,
                (std::mem::size_of::<PrototypeAssertion>()
                    + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
            )?;
            let ControlFlow::Continue(assertion): ControlFlow<(), PrototypeAssertion> =
                read_field(context, source, "assertion", 0)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            hasher.prototype(&assertion);
            Ok(ControlFlow::Continue(()))
        }
        FactKind::SwitchLayout => {
            consume_fixed_field::<SwitchLayout>(context, source, "layout", 0, |layout| {
                hasher.switch_layout(&layout);
                Ok(ControlFlow::Continue(()))
            })
        }
        FactKind::CrossReferences => consume_fixed_field::<ReferenceAssertion>(
            context,
            source,
            "assertion",
            0,
            |assertion| {
                hasher.reference_assertion(&assertion);
                Ok(ControlFlow::Continue(()))
            },
        ),
        FactKind::CallTargets | FactKind::SwitchTargets => {
            with_field_result(context, source, "targets", 0, |targets| {
                consume_fixed_field::<SetExtent>(context, targets, "extent", 1, |extent| {
                    with_field_result(context, targets, "members", 0, |members| {
                        let ControlFlow::Continue(members) =
                            SourceIdentityElements::<StageAddress>::new(
                                context, members, "members",
                            )?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        hasher.targets_from(extent, members)
                    })
                })
            })
        }
        FactKind::Name => append_name(context, source, hasher, stable_fields),
        FactKind::Comment => with_text(context, source, "text", 0, |text| {
            hash_text(context, "text", text, |text| hasher.text_from(text))
        }),
        FactKind::NoReturn => {
            consume_fixed_field::<ReturnBehavior>(context, source, "behavior", 0, |behavior| {
                hasher.text(behavior.name());
                Ok(ControlFlow::Continue(()))
            })
        }
        FactKind::FunctionBoundaries => with_field_result(context, source, "body", 0, |body| {
            with_field_result(context, body, "ranges", 0, |ranges| {
                let ControlFlow::Continue(ranges) =
                    SourceIdentityElements::<StageRange>::new(context, ranges, "ranges")?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                hasher.elements_from(ranges, IdHasher::stage_range)
            })
        }),
    }
}

fn append_name(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    hasher: &mut IdHasher,
    stable_fields: bool,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    with_text(context, source, "name", 0, |name| {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _role = context.reserve(
            1,
            (size_of::<NameRole>() + size_of::<ScratchGrant<'_>>()) as u64,
        )?;
        let read_role = if stable_fields {
            read_stored_direct_field::<NameRole>
        } else {
            read_field::<NameRole>
        };
        let ControlFlow::Continue(role) = read_role(context, source, "role", 1)? else {
            return Ok(ControlFlow::Break(()));
        };
        hash_text(context, "name", name, |name| hasher.name_from(name, role))
    })
}

/// Reads the role independently of the name payload from the validated stored row.
pub(super) fn append_verified_name(
    context: &SourceContext<'_>,
    content: &SourceObject<'_>,
    hasher: &mut IdHasher,
    checked_role: Option<NameRole>,
) -> Result<ControlFlow<(), bool>, ContentProjectionError> {
    const NAME: &[&str] = &["value", "name"];
    let bytes = const {
        checked_workspace_size(
            0,
            &[
                size_of::<NameRole>(),
                size_of::<Option<NameRole>>(),
                size_of::<bool>(),
                size_of::<(&SourceContext<'_>, &SourceObject<'_>, &mut IdHasher)>(),
                size_of::<Result<ControlFlow<(), bool>, ContentProjectionError>>(),
                size_of::<ScratchGrant<'_>>(),
            ],
        )
    }?;
    let frame = context.reserve(1, bytes);
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame?;
    let role = if let Some(role) = checked_role {
        if context.checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        role
    } else {
        // Establish name presence before interpreting the role. Positional models retain
        // the complete typed replay, which owns their positional field rules.
        match replay_member(context, content, NAME, |node| {
            Ok(ControlFlow::Continue(matches!(node, SourceNode::Text(_))))
        })? {
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            ControlFlow::Continue(false) => return Ok(ControlFlow::Continue(false)),
            ControlFlow::Continue(true) => {}
        }
        let frame = context.reserve(
            1,
            size_of::<Result<ControlFlow<(), NameRole>, ContentProjectionError>>() as u64,
        );
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame?;
        let ControlFlow::Continue(role) = replay_member(context, content, &["value"], |node| {
            read_stored_direct_field::<NameRole>(context, node, "role", 1)
        })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        drop(frame);
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        role
    };
    replay_text_member(context, content, NAME, |node| {
        consume_text_node(node, &mut |text| {
            hash_text(context, "name", text, |text| hasher.name_from(text, role))
        })
    })
    .map(|outcome| outcome.map_continue(|()| true))
}
