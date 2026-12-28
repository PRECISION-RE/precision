use super::source_consumer::SourceConsumer;
use std::ops::ControlFlow;

use precision_wire_model::{Projection, ProjectionError, SourceContext, SourceNode};

macro_rules! type_size_sum {
    ($($component:ty),+ $(,)?) => {{
        const { match 'sum: {
            let mut bytes = 0_usize;
            $(
                let Some(total) = bytes.checked_add(size_of::<$component>()) else {
                    break 'sum None;
                };
                bytes = total;
            )+
            if (bytes as u128) > (u64::MAX as u128) {
                break 'sum None;
            }
            Some(bytes as u64)
        } {
            Some(bytes) => Ok(bytes),
            None => Err(ProjectionError::WorkspaceSizeOverflow),
        }}
    }};
}

pub(super) fn reserve<'account>(
    context: &SourceContext<'account>,
    bytes: u64,
) -> Result<ControlFlow<(), precision_wire_model::ScratchGrant<'account>>, ProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let grant = context.reserve(1, bytes);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(grant?))
}

pub(super) fn retain_failure(
    capture: &precision_wire_model::TypedFailureCapture,
    result: Result<Projection, ProjectionError>,
) -> Result<Projection, ProjectionError> {
    match result {
        Ok(projection) => Ok(projection),
        Err(source) => match capture.capture() {
            Ok(true) => Err(source),
            Ok(false) => Ok(Projection::Stopped),
            Err(prior) => Err(prior),
        },
    }
}

pub(super) fn scope_bytes<State, Callback, Constructor>(
    _: Constructor,
) -> Result<u64, ProjectionError>
where
    Constructor: FnOnce(State) -> Callback,
{
    type_size_sum!(
        fn(State) -> Callback,
        Result<(u64, u64), ProjectionError>, Result<(u64, u64), ProjectionError>,
        Result<precision_wire_model::ScratchGrant<'_>, precision_wire_model::ScratchRefusal>,
        Result<precision_wire_model::ScratchGrant<'_>, ProjectionError>,
        Result<ControlFlow<(), precision_wire_model::ScratchGrant<'_>>, ProjectionError>,
        Result<ControlFlow<(), precision_wire_model::ScratchGrant<'_>>, ProjectionError>,
        precision_wire_model::ScratchGrant<'_>, Result<u64, ProjectionError>,
        Result<u64, ProjectionError>, Result<Projection, ProjectionError>, Result<Projection, ProjectionError>,
    )
}

pub(super) fn scope_bootstrap_bytes<State, Callback, Constructor>(
    _: Constructor,
) -> Result<u64, ProjectionError>
where
    Constructor: FnOnce(State) -> Callback,
{
    type_size_sum!(
        Constructor, Result<(u64, u64), ProjectionError>, Result<u64, ProjectionError>,
        Result<precision_wire_model::ScratchGrant<'_>, precision_wire_model::ScratchRefusal>,
        Result<ControlFlow<(), precision_wire_model::ScratchGrant<'_>>, ProjectionError>,
        Result<ControlFlow<(), precision_wire_model::ScratchGrant<'_>>, ProjectionError>,
        precision_wire_model::ScratchGrant<'_>, u64, Result<Projection, ProjectionError>,
    )
}

pub(super) fn construct<'call, 'account: 'call, 'visitor: 'call>(
    state: (
        &'call SourceContext<'account>,
        &'call mut SourceConsumer<'visitor>,
    ),
) -> impl FnMut(SourceNode<'_>) -> ControlFlow<()> + 'call {
    move |node| (state.1)(state.0, node)
}

pub(super) fn reservation_bytes<State, Callback, Constructor>(
    _: Constructor,
) -> Result<(u64, u64), ProjectionError>
where
    Constructor: FnOnce(State) -> Callback,
{
    let construction = type_size_sum!(State, State, fn(State) -> Callback, Callback)?;
    let resident = type_size_sum!(Callback, SourceNode<'_>, Result<Projection, ProjectionError>, Result<Projection, ProjectionError>)?;
    Ok((construction, resident))
}

#[cfg(test)]
mod tests {
    use super::construct;

    fn item_storage<State, Callback, Constructor>(_: &Constructor) -> (usize, bool)
    where
        Constructor: FnOnce(State) -> Callback,
    {
        (
            size_of::<Constructor>(),
            std::mem::needs_drop::<Constructor>(),
        )
    }

    #[test]
    fn named_source_callback_sizing_item_has_no_owned_storage_or_drop() {
        assert_eq!(item_storage(&construct), (0, false));
    }
}
