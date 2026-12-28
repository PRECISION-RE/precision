/// The physical state of a family generation, recorded in its descriptor.
///
/// An active family is read and written through the routes that name it. A sealed family keeps its tables and
/// rows exactly as they were when it was sealed: no route names it, no reader resolves a namespace through it and
/// no writer touches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FamilyState {
    /// The family is read and written through its routes.
    Active,
    /// The family is preserved in place and routed to by nothing.
    Sealed,
}

impl FamilyState {
    /// Stored byte of the active state.
    const ACTIVE_BYTE: u8 = 1;
    /// Stored byte of the sealed state.
    const SEALED_BYTE: u8 = 2;

    /// The stored byte of this state.
    pub(crate) const fn byte(self) -> u8 {
        match self {
            Self::Active => Self::ACTIVE_BYTE,
            Self::Sealed => Self::SEALED_BYTE,
        }
    }

    /// The state a stored byte spells, `None` for any other byte.
    pub(crate) const fn of_byte(byte: u8) -> Option<Self> {
        match byte {
            Self::ACTIVE_BYTE => Some(Self::Active),
            Self::SEALED_BYTE => Some(Self::Sealed),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FamilyState;

    #[test]
    fn each_state_is_pinned_to_its_stored_byte_and_round_trips() {
        assert_eq!(FamilyState::Active.byte(), 1);
        assert_eq!(FamilyState::Sealed.byte(), 2);
        for state in [FamilyState::Active, FamilyState::Sealed] {
            assert_eq!(FamilyState::of_byte(state.byte()), Some(state));
        }
    }

    #[test]
    fn a_byte_that_spells_no_state_is_not_a_state() {
        for byte in [0, 3, u8::MAX] {
            assert_eq!(FamilyState::of_byte(byte), None);
        }
    }
}
