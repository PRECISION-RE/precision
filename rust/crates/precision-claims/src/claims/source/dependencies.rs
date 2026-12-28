use std::ops::ControlFlow;

use precision_wire_model::{
    CanonicalSequence, CanonicalSequenceError, Projection, ScratchGrant, SourceContext, SourceNode,
    push_charged,
};

use crate::FactKey;

use super::error::ContentProjectionError;
use super::field::{visit_models, with_present_field};

/// Normalized dependency count and the original deferred canonical verdict.
pub(super) struct Dependencies {
    pub(super) count: usize,
    pub(super) order: Option<CanonicalSequenceError>,
}

/// Counts canonical input without retaining it; noncanonical input needs admitted normalization state.
pub(super) fn read_dependencies(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    position: usize,
    checked_empty: bool,
) -> Result<ControlFlow<(), Dependencies>, ContentProjectionError> {
    if checked_empty {
        return Ok(
            checkpoint_empty_dependencies(context)?.map_continue(|()| Dependencies {
                count: 0,
                order: None,
            }),
        );
    }
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let ControlFlow::Continue(selected) =
        with_present_field(context, source, "dependencies", position, |dependencies| {
            let state_memory = context.reserve(
                1,
                (std::mem::size_of::<CanonicalSequence<FactKey>>()
                    + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
            )?;
            let mut count = 0;
            let mut order = CanonicalSequence::new();
            let outcome =
                visit_models::<FactKey>(context, dependencies, "dependencies", &mut |key| {
                    count += 1;
                    order.admit(key);
                    Ok(ControlFlow::Continue(()))
                })?;
            if outcome == Projection::Stopped {
                return Ok(ControlFlow::Break(()));
            }
            let order = order.finish().err();
            drop(state_memory);
            if order.is_some() {
                let _normalization_memory = context.reserve(
                    1,
                    (std::mem::size_of::<Vec<FactKey>>()
                        + std::mem::size_of::<Option<ScratchGrant<'_>>>()
                        + std::mem::size_of::<ScratchGrant<'_>>()) as u64,
                )?;
                let mut grant = None;
                let mut normalized = Vec::new();
                let outcome =
                    visit_models::<FactKey>(context, dependencies, "dependencies", &mut |key| {
                        push_charged(context, &mut normalized, &mut grant, key)?;
                        Ok(ControlFlow::Continue(()))
                    })?;
                if outcome == Projection::Stopped {
                    return Ok(ControlFlow::Break(()));
                }
                super::super::dependency_order::normalize_dependencies(&mut normalized);
                count = normalized.len();
            }
            Ok(ControlFlow::Continue((count, order)))
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let (count, order) = selected.unwrap_or((0, None));
    Ok(ControlFlow::Continue(Dependencies { count, order }))
}

/// Exercises the original source boundary for an already proved empty list.
pub(super) fn checkpoint_empty_dependencies(
    context: &SourceContext<'_>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(context.checkpoint()?)
}
