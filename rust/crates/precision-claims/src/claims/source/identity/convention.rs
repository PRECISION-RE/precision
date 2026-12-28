use std::ops::ControlFlow;

use precision_binary_model::{BitCount, ByteCount};
use precision_wire_model::{ScratchGrant, SourceContext, SourceNode};

use crate::{ConventionAssertion, claims::IdHasher, value::ConventionAssertionScope};

use super::super::{
    error::ContentProjectionError,
    field::{consume_fixed_field, with_field_result},
    value_scope::read_convention_scope,
};
use super::{
    elements::SourceIdentityElements,
    text::{hash_text, with_text},
};

/// Complete convention payload through shared label, cleanup and physical-piece encoders.
pub(super) fn append_convention(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    hasher: &mut IdHasher,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _memory = context.reserve(
        1,
        (std::mem::size_of::<ConventionAssertionScope>()
            + std::mem::size_of::<Result<ControlFlow<()>, ContentProjectionError>>()
            + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
    )?;
    let ControlFlow::Continue(scope) = read_convention_scope(context, source)? else {
        return Ok(ControlFlow::Break(()));
    };
    match scope {
        ConventionAssertionScope::Label => with_text(context, source, "name", 0, |name| {
            hash_text(context, "name", name, |name| {
                hasher.convention_label_from(name)
            })
        }),
        ConventionAssertionScope::StackCleanup => {
            consume_fixed_field::<ByteCount>(context, source, "bytes", 0, |bytes| {
                let _assertion_memory = context.reserve(
                    1,
                    (std::mem::size_of::<ConventionAssertion>()
                        + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
                )?;
                hasher.convention(&ConventionAssertion::StackCleanup { bytes });
                Ok(ControlFlow::Continue(()))
            })
        }
        ConventionAssertionScope::ParameterLocation(_)
        | ConventionAssertionScope::ReturnLocation(_) => {
            with_field_result(context, source, "storage", 1, |storage| {
                consume_fixed_field::<BitCount>(context, storage, "size", 0, |size| {
                    with_field_result(context, storage, "pieces", 1, |pieces| {
                        let ControlFlow::Continue(pieces) =
                            SourceIdentityElements::<precision_abi::StoragePiece>::new(
                                context, pieces, "pieces",
                            )?
                        else {
                            return Ok(ControlFlow::Break(()));
                        };
                        hasher.convention_storage_from(size, pieces)
                    })
                })
            })
        }
    }
}
