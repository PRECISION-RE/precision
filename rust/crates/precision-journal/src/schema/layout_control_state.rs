/// Initialization state of a store whose layout control is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutControlState {
    /// The store is initialized: its families exist and its routes are admitted.
    Initialized,
    /// The control is established and the derived families are awaiting their first materialization.
    PendingMaterialization,
}

impl LayoutControlState {
    /// The persisted byte of this state.
    pub(crate) const fn byte(self) -> u8 {
        match self {
            Self::Initialized => 1,
            Self::PendingMaterialization => 2,
        }
    }

    /// The state a persisted byte names, `None` for a byte no state uses.
    pub(crate) const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Initialized),
            2 => Some(Self::PendingMaterialization),
            _ => None,
        }
    }
}
