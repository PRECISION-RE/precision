//! Fixed physical occupancy of the register universe.
//!
//! The register identities form a fixed universe: eight general, eight x87, eight MMX and eight XMM registers,
//! 2432 bits in all. Their occupancy is one bit set per identity, so its size does not depend on the value.

use precision_binary_model::{X86Register, X86Register32};

use super::RegisterSlice;

/// Number of register identities in the fixed universe.
pub(super) const REGISTER_IDENTITIES: usize = 32;

/// A physical bit of a register identity that an earlier slice already occupies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Occupied;

/// Fixed occupancy of the register universe: bit `n` of identity `k` is set when a slice covers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RegisterOccupancy {
    identities: [u128; REGISTER_IDENTITIES],
}

impl RegisterOccupancy {
    /// Retains fixed physical-register workspace through validation.
    ///
    /// # Errors
    /// Original source scratch refusal before register validation.
    pub(super) fn reserve<'account>(
        context: &precision_wire_model::SourceContext<'account>,
    ) -> Result<precision_wire_model::ScratchGrant<'account>, precision_wire_model::ScratchRefusal>
    {
        context.reserve(1, size_of::<Self>() as u64)
    }

    /// Occupancy with no slice admitted.
    pub(super) const fn new() -> Self {
        Self {
            identities: [0; REGISTER_IDENTITIES],
        }
    }

    /// Marks the bits of `slice` occupied.
    ///
    /// # Errors
    /// [`Occupied`] when a bit of the slice is already occupied; nothing is marked then.
    pub(super) fn admit(&mut self, slice: RegisterSlice) -> Result<(), Occupied> {
        let identity = register_identity(slice.register());
        // `register_identity` yields only positions of the universe, so this lookup always succeeds; a position
        // outside the universe would be refused as occupied rather than indexed.
        let Some(occupancy) = self.identities.get_mut(identity) else {
            return Err(Occupied);
        };
        let mask = slice_mask(slice.offset().get(), slice.size().get());
        if *occupancy & mask != 0 {
            return Err(Occupied);
        }
        *occupancy |= mask;
        Ok(())
    }
}

/// Position of a register identity in the fixed universe: the general bank, then x87, MMX and XMM.
pub(super) fn register_identity(register: X86Register) -> usize {
    match register {
        X86Register::General { register } => general_identity(register),
        X86Register::FloatingPoint { index } => 8 + usize::from(index.get()),
        X86Register::Mmx { index } => 16 + usize::from(index.get()),
        X86Register::Xmm { index } => 24 + usize::from(index.get()),
    }
}

fn general_identity(register: X86Register32) -> usize {
    match register {
        X86Register32::Eax => 0,
        X86Register32::Ecx => 1,
        X86Register32::Edx => 2,
        X86Register32::Ebx => 3,
        X86Register32::Esp => 4,
        X86Register32::Ebp => 5,
        X86Register32::Esi => 6,
        X86Register32::Edi => 7,
    }
}

/// The bits from `offset` for `size`. Validated slices end within their register, at most 128 bits wide.
fn slice_mask(offset: u64, size: u64) -> u128 {
    let ones = if size >= 128 {
        u128::MAX
    } else {
        (1_u128 << size) - 1
    };
    ones << offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RegisterSlice;
    use precision_binary_model::{BitCount, X86RegisterIndex};

    #[test]
    fn register_workspace_keeps_its_exact_original_account_boundary() {
        use precision_wire_model::{ScratchRefusal, SourceContext};
        let bytes = size_of::<RegisterOccupancy>() as u64;
        for limit in [32 + bytes - 1, 32 + bytes] {
            let account = precision_fixtures::SourceScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(32, 1).unwrap();
            let grant = RegisterOccupancy::reserve(&context);
            if limit == 32 + bytes {
                let grant = grant.unwrap();
                assert_eq!(account.retained(), 32 + bytes);
                assert_eq!(account.refusal(), None);
                drop(grant);
            } else {
                assert!(matches!(grant, Err(ScratchRefusal)));
                assert_eq!(account.refusal(), Some((32, bytes)));
            }
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    fn general(register: X86Register32, offset: u64, size: u64) -> RegisterSlice {
        RegisterSlice::builder()
            .register(X86Register::General { register })
            .offset(BitCount::new(offset))
            .size(BitCount::new(size))
            .build()
            .unwrap()
    }

    fn xmm(index: u8, offset: u64, size: u64) -> RegisterSlice {
        RegisterSlice::builder()
            .register(X86Register::Xmm {
                index: X86RegisterIndex::new(index).unwrap(),
            })
            .offset(BitCount::new(offset))
            .size(BitCount::new(size))
            .build()
            .unwrap()
    }

    #[test]
    fn the_universe_has_thirty_two_identities_of_2432_bits() {
        let mut seen = [false; REGISTER_IDENTITIES];
        let mut bits = 0;
        let mut registers = Vec::new();
        for register in [
            X86Register32::Eax,
            X86Register32::Ecx,
            X86Register32::Edx,
            X86Register32::Ebx,
            X86Register32::Esp,
            X86Register32::Ebp,
            X86Register32::Esi,
            X86Register32::Edi,
        ] {
            registers.push(X86Register::General { register });
        }
        for index in 0..8 {
            let index = X86RegisterIndex::new(index).unwrap();
            registers.push(X86Register::FloatingPoint { index });
            registers.push(X86Register::Mmx { index });
            registers.push(X86Register::Xmm { index });
        }
        assert_eq!(registers.len(), REGISTER_IDENTITIES);
        for register in registers {
            let identity = register_identity(register);
            assert!(!seen[identity], "identity {identity} is shared");
            seen[identity] = true;
            bits += register.width().get();
        }
        assert!(seen.iter().all(|&covered| covered));
        assert_eq!(bits, 2432);
    }

    #[test]
    fn disjoint_slices_of_one_identity_are_admitted_and_overlaps_are_refused() {
        let mut occupancy = RegisterOccupancy::new();
        assert_eq!(occupancy.admit(general(X86Register32::Eax, 0, 16)), Ok(()));
        assert_eq!(occupancy.admit(general(X86Register32::Eax, 16, 16)), Ok(()));
        assert_eq!(
            occupancy.admit(general(X86Register32::Eax, 8, 4)),
            Err(Occupied)
        );
        assert_eq!(occupancy.admit(general(X86Register32::Ecx, 0, 32)), Ok(()));
    }

    #[test]
    fn a_refused_slice_marks_nothing() {
        let mut occupancy = RegisterOccupancy::new();
        assert_eq!(occupancy.admit(general(X86Register32::Eax, 0, 8)), Ok(()));
        let before = occupancy.clone();
        assert_eq!(
            occupancy.admit(general(X86Register32::Eax, 4, 16)),
            Err(Occupied)
        );
        assert_eq!(occupancy, before);
    }

    #[test]
    fn a_full_width_xmm_slice_occupies_every_bit_of_its_identity() {
        let mut occupancy = RegisterOccupancy::new();
        assert_eq!(occupancy.admit(xmm(3, 0, 128)), Ok(()));
        assert_eq!(occupancy.admit(xmm(3, 127, 1)), Err(Occupied));
        assert_eq!(occupancy.admit(xmm(4, 127, 1)), Ok(()));
    }
}
