mod consumer;
mod delivery;
mod execution;
mod outcomes;
mod return_admission;
#[cfg(test)]
mod slot;
mod state;

pub(crate) use delivery::RootDelivery;
pub(crate) use execution::{
    child_outcome, root_protocol, run_local_node_root, run_reported_local_node_root,
    try_root_protocol, try_root_protocol_from_state_in, try_root_protocol_from_state_with_transfer,
    try_root_protocol_in_bound_return, try_root_protocol_located, try_root_protocol_with_context,
};
pub(crate) use return_admission::{
    admit_bound_projection_return, admit_located_return, admit_mapped_return, admit_return,
};

/// The receiver environment is no longer live when the protocol returns its located verdict.
pub(crate) fn local_node_root_bytes<Visitor: ?Sized>(
    receiver: usize,
) -> Result<u64, crate::ProjectionError> {
    use crate::traversal::root_scope::Located;
    use std::{convert::Infallible, ops::ControlFlow};
    let finishing = size_of::<Result<Result<crate::Projection, Infallible>, Located>>()
        + size_of::<ControlFlow<()>>();
    local_node_workspace::<Visitor>(receiver, finishing)
}

pub(crate) fn reported_local_node_root_bytes<Visitor: ?Sized, E>(
    receiver: usize,
) -> Result<u64, crate::ProjectionError> {
    use crate::traversal::root_scope::Located;
    use std::ops::ControlFlow;
    let selecting = size_of::<Result<ControlFlow<()>, E>>() + size_of::<Option<Located>>();
    let returned = size_of::<Result<Result<crate::Projection, E>, Located>>();
    local_node_workspace::<Visitor>(receiver, selecting.max(returned))
}

fn local_node_workspace<Visitor: ?Sized>(
    receiver: usize,
    finishing: usize,
) -> Result<u64, crate::ProjectionError> {
    let delivering = local_node_delivery_bytes::<Visitor>(receiver)?;
    crate::checked_workspace_size(
        delivering.max(finishing as u64),
        &[size_of::<state::RootProtocolState>()],
    )
}

/// The live state while a caller-admitted source lends its node.
pub(crate) fn local_node_delivering_bytes<Visitor: ?Sized>(
    receiver: usize,
) -> Result<u64, crate::ProjectionError> {
    let delivering = local_node_delivery_bytes::<Visitor>(receiver)?;
    crate::checked_workspace_size(delivering, &[size_of::<state::RootProtocolState>()])
}

fn local_node_delivery_bytes<Visitor: ?Sized>(
    receiver: usize,
) -> Result<u64, crate::ProjectionError> {
    use state::RootProtocolState;
    use std::ops::ControlFlow;

    crate::checked_workspace_size(
        0,
        &[
            receiver,
            size_of::<(&RootProtocolState, &mut Visitor)>(),
            size_of::<&mut Visitor>(),
            size_of::<ControlFlow<()>>(),
        ],
    )
}

pub(crate) fn local_root_workspace_bytes<E>() -> Result<u64, crate::ProjectionError> {
    use std::ops::ControlFlow;
    let producer_reply = size_of::<Result<ControlFlow<()>, E>>();
    let delivering = crate::checked_workspace_size(
        0,
        &[
            size_of::<&state::RootProtocolState>(),
            size_of::<&mut RootDelivery<'_>>(),
            size_of::<&mut dyn FnMut() -> ControlFlow<()>>().max(producer_reply),
        ],
    )?;
    // The last consumer and its borrowed delivery are gone before the
    // root selects the producer reply and the original protocol verdict.
    let finishing = crate::checked_workspace_size(
        0,
        &[
            producer_reply,
            size_of::<Result<Result<crate::Projection, E>, crate::traversal::root_scope::Located>>(
            ),
        ],
    )?;
    crate::checked_workspace_size(
        delivering.max(finishing),
        &[size_of::<state::RootProtocolState>()],
    )
}
