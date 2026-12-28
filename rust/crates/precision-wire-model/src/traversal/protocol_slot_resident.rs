use crate::ScratchGrant;

use super::protocol_slot::ProtocolSlot;
use super::root_scope::RootScope;

/// A resident slot whose root scope outlives its value and grant.
pub(crate) struct ProtocolSlotResident<'account, Value> {
    pub(crate) slot: ProtocolSlot<Value, ScratchGrant<'account>>,
    _scope: RootScope,
}

impl<'account, Value> ProtocolSlotResident<'account, Value> {
    pub(crate) fn new(slot: ProtocolSlot<Value, ScratchGrant<'account>>, scope: RootScope) -> Self {
        Self {
            slot,
            _scope: scope,
        }
    }

    /// Drops the resident value while retaining its root scope and grant.
    pub(super) fn retire_value(self) -> (RootScope, ScratchGrant<'account>) {
        let Self {
            slot,
            _scope: scope,
        } = self;
        (scope, slot.retire_value())
    }
}
