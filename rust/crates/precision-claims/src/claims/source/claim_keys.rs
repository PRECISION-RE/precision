use std::ops::ControlFlow;

use precision_wire_model::{ScratchGrant, SourceContext, SourceNode, projection_checkpoint};

use crate::{ClaimId, Element};

use super::{
    claim_fields, content_fields,
    error::ContentProjectionError,
    field::{read_field, with_content_field_result},
};

/// Reads the two fixed source keys. The caller owns the returned fields and any enclosing proof.
pub(in crate::claims) fn read_claim_keys(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), (ClaimId, Element)>, ContentProjectionError> {
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<ClaimId>(),
                size_of::<Element>(),
                size_of::<&SourceContext<'_>>(),
                size_of::<SourceNode<'_>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<Result<ControlFlow<(), ClaimId>, ContentProjectionError>>(),
                size_of::<Result<ControlFlow<(), Element>, ContentProjectionError>>(),
                size_of::<Result<ControlFlow<(), (ClaimId, Element)>, ContentProjectionError>>(),
            ],
        )
    }?;
    let scope = context.reserve(1, bytes);
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _scope = scope?;
    let ControlFlow::Continue(id) =
        read_field(context, source, claim_fields::ID, claim_fields::ID_POSITION)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let element = with_content_field_result(
        context,
        source,
        claim_fields::CONTENT,
        claim_fields::CONTENT_POSITION,
        |content| {
            read_field(
                context,
                content,
                "element",
                content_fields::ELEMENT_POSITION,
            )
        },
    )?;
    Ok(element.map_continue(|element| (id, element)))
}
