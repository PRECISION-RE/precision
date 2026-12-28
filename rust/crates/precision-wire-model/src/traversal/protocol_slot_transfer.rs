use crate::ScratchGrant;
use std::ops::ControlFlow;

use super::protocol_slot_resident::ProtocolSlotResident;
use super::root_scope::{Located, RootScope};

/// Construction storage and the scoped resident slot awaiting handoff.
pub(crate) struct ProtocolSlotTransfer<'account, Value> {
    pub(crate) construction: Option<ScratchGrant<'account>>,
    pub(crate) resident: ProtocolSlotResident<'account, Value>,
    pub(crate) scope: RootScope,
}

impl<Value> ProtocolSlotTransfer<'_, Value> {
    /// Retires construction storage after the caller has received this transfer.
    pub(crate) fn finish_construction(&mut self) -> Result<ControlFlow<()>, Located> {
        let before = crate::traversal::projection_checkpoint_located();
        drop(self.construction.take());
        match before {
            Ok(ControlFlow::Continue(())) => crate::traversal::projection_checkpoint_located(),
            other => other,
        }
    }
}

impl<'account, Value> ProtocolSlotTransfer<'account, Value> {
    /// Ends the adapter's borrows while keeping its root scopes and resident grant alive.
    pub(crate) fn retire_value(self) -> (RootScope, RootScope, ScratchGrant<'account>) {
        let Self {
            construction,
            resident,
            scope,
        } = self;
        debug_assert!(construction.is_none());
        let (resident_scope, grant) = resident.retire_value();
        (scope, resident_scope, grant)
    }
}

/// Bytes for the incoming transfer and construction-release handoff.
pub(crate) fn handoff_bytes<Value>() -> Result<u64, crate::ProjectionError> {
    crate::checked_workspace_size(
        0,
        &[
            size_of::<Result<ControlFlow<(), ProtocolSlotTransfer<'_, Value>>, Located>>(),
            size_of::<Option<ScratchGrant<'_>>>(),
            size_of::<Option<ScratchGrant<'_>>>(),
            size_of::<Result<ControlFlow<()>, Located>>(),
            size_of::<Result<ControlFlow<()>, Located>>(),
        ],
    )
}

/// Admits the incoming transfer before slot construction.
pub(crate) fn admit_handoff<'account, Value>(
    context: &crate::SourceContext<'account>,
) -> Result<ControlFlow<(), ScratchGrant<'account>>, Located> {
    admit_handoff_with_additional::<Value>(context, 0)
}

/// Admits a transfer and its caller's live classification storage.
pub(crate) fn admit_handoff_with_additional<'account, Value>(
    context: &crate::SourceContext<'account>,
    additional_bytes: usize,
) -> Result<ControlFlow<(), ScratchGrant<'account>>, Located> {
    if crate::traversal::projection_checkpoint_located()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = handoff_bytes::<Value>()
        .and_then(|bytes| crate::checked_workspace_size(bytes, &[additional_bytes]))
        .map_err(super::root_scope::record_located)?;
    let grant = context
        .reserve(1, bytes)
        .map_err(|source| super::root_scope::record_located(source.into()));
    if crate::traversal::projection_checkpoint_located()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(grant?))
}
