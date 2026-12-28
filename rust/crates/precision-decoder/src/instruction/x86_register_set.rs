use precision_binary_model::X86Register32;

/// Set of general-purpose registers, each counted whole for any of its parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct X86RegisterSet(u8);

impl X86RegisterSet {
    /// The empty set.
    pub const NONE: Self = Self(0);

    /// The set with `register` added.
    #[must_use]
    pub const fn with(self, register: X86Register32) -> Self {
        Self(self.0 | Self::bit(register))
    }

    /// The set with `register` taken out.
    #[must_use]
    pub const fn without(self, register: X86Register32) -> Self {
        Self(self.0 & !Self::bit(register))
    }

    /// Whether the set holds `register`.
    #[must_use]
    pub const fn contains(self, register: X86Register32) -> bool {
        self.0 & Self::bit(register) != 0
    }

    const fn bit(register: X86Register32) -> u8 {
        match register {
            X86Register32::Eax => 1 << 0,
            X86Register32::Ecx => 1 << 1,
            X86Register32::Edx => 1 << 2,
            X86Register32::Ebx => 1 << 3,
            X86Register32::Esp => 1 << 4,
            X86Register32::Ebp => 1 << 5,
            X86Register32::Esi => 1 << 6,
            X86Register32::Edi => 1 << 7,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{X86Register32, X86RegisterSet};

    #[test]
    fn each_register_has_its_own_place_in_the_set() {
        let registers = [
            X86Register32::Eax,
            X86Register32::Ecx,
            X86Register32::Edx,
            X86Register32::Ebx,
            X86Register32::Esp,
            X86Register32::Ebp,
            X86Register32::Esi,
            X86Register32::Edi,
        ];
        for added in registers {
            let set = X86RegisterSet::NONE.with(added);
            for register in registers {
                assert_eq!(set.contains(register), register == added);
                assert_eq!(
                    set.with(register).without(added).contains(register),
                    register != added
                );
            }
        }
    }
}
