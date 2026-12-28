use std::ops::ControlFlow;

use precision_attribution::{AttributionField, DecisionOrigin, LlmPresenceKind, TrackingLevel};
use precision_wire_model::{
    ScratchGrant, SourceContext, SourceNode, SourceShape, SourceShapeError, WireText,
};

use crate::claims::IdHasher;

use super::super::{
    error::ContentProjectionError,
    field::{consume_fixed_field, read_field, with_field_result, with_optional_field},
};
use super::text::{consume_text_node, hash_text, with_text};

const PARTICIPATION_POSITION: usize = 2;

/// Retained attribution fields in the authoritative tracking-level order.
#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
pub(super) fn append_attribution(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    hasher: &mut IdHasher,
    stable_fields: bool,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<TrackingLevel>()
            + std::mem::size_of::<std::slice::Iter<'_, AttributionField>>()
            + std::mem::size_of::<AttributionField>()
            + std::mem::size_of::<bool>()
            + std::mem::size_of::<Result<ControlFlow<()>, ContentProjectionError>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let ControlFlow::Continue(level) = read_tracking_level(context, source)? else {
        return Ok(ControlFlow::Break(()));
    };
    hasher.text(level.name());
    for &field in level.retained_fields() {
        let outcome = match field {
            AttributionField::Client => with_text(context, source, "client", 0, |text| {
                hash_text(context, "client", text, |text| {
                    hasher.attribution_entry_from(field, text)
                })
            })?,
            AttributionField::Author => with_text(context, source, "author", 1, |text| {
                hash_text(context, "author", text, |text| {
                    hasher.attribution_entry_from(field, text)
                })
            })?,
            AttributionField::LlmPresence => {
                let _presence_memory = context.reserve(
                    1,
                    (std::mem::size_of::<Option<()>>()
                        + std::mem::size_of::<bool>()
                        + std::mem::size_of::<LlmPresenceKind>()
                        + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
                )?;
                let ControlFlow::Continue(present) =
                    with_optional_field(context, source, "llm", PARTICIPATION_POSITION, |_| {
                        Ok(ControlFlow::Continue(()))
                    })?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let present = present.is_some();
                let text = WireText::Utf8(LlmPresenceKind::from_participation(present).name());
                hash_text(context, "llm", text, |text| {
                    hasher.attribution_entry_from(field, text)
                })?
            }
            AttributionField::Model => {
                with_optional_field(context, source, "llm", PARTICIPATION_POSITION, |llm| {
                    with_optional_field(context, llm, "model", 0, |node| {
                        consume_text_node(node, &mut |text| {
                            hash_text(context, "model", text, |text| {
                                hasher.attribution_entry_from(field, text)
                            })
                        })
                    })
                    .map(|flow| flow.map_continue(|_| ()))
                })?
                .map_continue(|_| ())
            }
            AttributionField::DecisionOrigin => {
                if level == TrackingLevel::Reduced && !stable_fields {
                    consume_fixed_field::<DecisionOrigin>(
                        context,
                        source,
                        "decision_origin",
                        1,
                        |origin| {
                            hash_text(
                                context,
                                "decision_origin",
                                WireText::Utf8(origin.name()),
                                |text| hasher.attribution_entry_from(field, text),
                            )
                        },
                    )?
                } else if level == TrackingLevel::Reduced {
                    let ControlFlow::Continue(origin) = read_stored_origin(context, source)? else {
                        return Ok(ControlFlow::Break(()));
                    };
                    hash_text(
                        context,
                        "decision_origin",
                        WireText::Utf8(origin.name()),
                        |text| hasher.attribution_entry_from(field, text),
                    )?
                } else {
                    let _origin_memory = context.reserve(
                        1,
                        (std::mem::size_of::<Option<DecisionOrigin>>()
                            + std::mem::size_of::<DecisionOrigin>()
                            + std::mem::size_of::<ScratchGrant<'_>>())
                            as u64,
                    )?;
                    let ControlFlow::Continue(declared) = with_optional_field(
                        context,
                        source,
                        "llm",
                        PARTICIPATION_POSITION,
                        |llm| {
                            if stable_fields {
                                read_stored_origin(context, llm)
                            } else {
                                read_field::<DecisionOrigin>(context, llm, "decision_origin", 1)
                            }
                        },
                    )?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    let origin = DecisionOrigin::from_participation(declared);
                    hash_text(
                        context,
                        "decision_origin",
                        WireText::Utf8(origin.name()),
                        |text| hasher.attribution_entry_from(field, text),
                    )?
                }
            }
        };
        if outcome.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(()))
}

/// Reads the canonical name of an origin already validated in the same immutable source.
pub(super) fn read_stored_origin(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), DecisionOrigin>, ContentProjectionError> {
    let _frame = context.reserve(
        1,
        (size_of::<Option<DecisionOrigin>>()
            + size_of::<Result<ControlFlow<(), Option<DecisionOrigin>>, ContentProjectionError>>()
            + size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let ControlFlow::Continue(origin) =
        with_field_result(context, source, "decision_origin", 1, |node| match node {
            SourceNode::Text(text) => read_origin_text(context, text),
            _ => Ok(ControlFlow::Continue(None)),
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    match origin {
        Some(origin) => Ok(ControlFlow::Continue(origin)),
        None => read_field::<DecisionOrigin>(context, source, "decision_origin", 1),
    }
}

pub(super) fn read_origin_text(
    context: &SourceContext<'_>,
    text: WireText<'_>,
) -> Result<ControlFlow<(), Option<DecisionOrigin>>, ContentProjectionError> {
    for origin in [DecisionOrigin::Human, DecisionOrigin::Llm] {
        match text.try_equals_in(origin.name(), context)? {
            ControlFlow::Continue(true) => return Ok(ControlFlow::Continue(Some(origin))),
            ControlFlow::Continue(false) => {}
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    }
    Ok(ControlFlow::Continue(None))
}

fn read_tracking_level(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), TrackingLevel>, ContentProjectionError> {
    with_field_result(context, source, "level", 0, |node| {
        let SourceNode::Text(text) = node else {
            return Err(SourceShapeError::Mismatch {
                expected: SourceShape::Text,
                found: node.shape(),
            }
            .into());
        };
        read_level_text(context, text)
    })
}

pub(super) fn read_level_text(
    context: &SourceContext<'_>,
    text: WireText<'_>,
) -> Result<ControlFlow<(), TrackingLevel>, ContentProjectionError> {
    for level in TrackingLevel::ALL {
        match text.try_equals_in(level.name(), context)? {
            ControlFlow::Continue(true) => return Ok(ControlFlow::Continue(level)),
            ControlFlow::Continue(false) => {}
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        }
    }
    Err(ContentProjectionError::Discriminator {
        field: "level",
        decoded_bytes: text.utf8_len(),
    })
}
