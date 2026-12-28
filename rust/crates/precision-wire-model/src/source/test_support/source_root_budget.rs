use std::ops::ControlFlow;

use crate::traversal::protocol_slot_resident::ProtocolSlotResident;
use crate::traversal::protocol_slot_transfer::ProtocolSlotTransfer;
use crate::traversal::root_scope::Located;
use crate::{ProjectionError, ScratchGrant, ScratchRefusal, SourceNode};

/// Returns the construction peak and visitor residency of one admitted source root.
pub(crate) fn source_root_budget<State, Scope>() -> (u64, u64) {
    type Grant<'account> = ScratchGrant<'account>;
    let setup = size_of::<State>()
        + size_of::<fn(State) -> Scope>()
        + size_of::<Result<ControlFlow<(), (Grant<'_>, Grant<'_>)>, ProjectionError>>()
        + size_of::<Result<ControlFlow<(), (Grant<'_>, Grant<'_>)>, ProjectionError>>()
        + size_of::<Result<ControlFlow<(), Grant<'_>>, Located>>()
        + size_of::<Result<ControlFlow<(), Grant<'_>>, Located>>()
        + size_of::<Result<ControlFlow<(), Grant<'_>>, ProjectionError>>()
        + size_of::<Result<Grant<'_>, ScratchRefusal>>()
        + size_of::<Result<Grant<'_>, ScratchRefusal>>()
        + size_of::<Result<Grant<'_>, Located>>()
        + size_of::<Grant<'_>>()
        + size_of::<Grant<'_>>()
        + size_of::<usize>()
        + size_of::<usize>();
    let visitor = size_of::<SourceNode<'_>>()
        + size_of::<SourceNode<'_>>()
        + size_of::<ControlFlow<()>>()
        + size_of::<Result<ControlFlow<()>, ProjectionError>>()
        + size_of::<Result<ControlFlow<()>, ProjectionError>>();
    let handoff = size_of::<Result<ControlFlow<(), ProtocolSlotTransfer<'_, Scope>>, Located>>()
        + size_of::<Option<Grant<'_>>>()
        + size_of::<Option<Grant<'_>>>()
        + size_of::<Result<ControlFlow<()>, Located>>()
        + size_of::<Result<ControlFlow<()>, Located>>();
    let construction = size_of::<ProtocolSlotTransfer<'_, Scope>>()
        + size_of::<Result<ControlFlow<(), ProtocolSlotTransfer<'_, Scope>>, Located>>()
        + size_of::<ProtocolSlotResident<'_, Scope>>()
        + size_of::<Grant<'_>>();
    let resident = size_of::<ProtocolSlotResident<'_, Scope>>();
    (
        (setup + visitor + handoff + construction + resident) as u64,
        (visitor + resident) as u64,
    )
}
