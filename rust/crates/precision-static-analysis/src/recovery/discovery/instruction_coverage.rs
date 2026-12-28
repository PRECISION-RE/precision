use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodedInstruction, InstructionLength};
use std::collections::BTreeMap;

/// Strict instruction interior, retaining boundaries and explicit overlapping decodings.
pub(in crate::recovery) fn contains_interior(
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    address: VirtualAddress,
) -> bool {
    let first = VirtualAddress::new(
        address
            .get()
            .saturating_sub(u64::from(InstructionLength::longest().get())),
    );
    instructions
        .range(first..=address)
        .any(|(start, instruction)| {
            start.get() < address.get()
                && start
                    .get()
                    .checked_add(u64::from(instruction.length().get()))
                    .is_some_and(|end| address.get() < end)
        })
}

/// Whether a decoded instruction holds one of the `length` bytes from `start`.
pub(in crate::recovery) fn overlaps(
    instructions: &BTreeMap<VirtualAddress, DecodedInstruction>,
    start: VirtualAddress,
    length: u64,
) -> bool {
    let end = VirtualAddress::new(start.get().saturating_add(length));
    contains_interior(instructions, start) || instructions.range(start..end).next().is_some()
}

#[cfg(test)]
mod tests {
    use super::{contains_interior, overlaps};
    use precision_binary_model::VirtualAddress;
    use precision_decoder::{DecodedInstruction, InstructionLength, Mnemonic, TypedInstruction};
    use std::collections::BTreeMap;

    #[test]
    fn a_range_overlaps_an_instruction_from_its_first_byte_to_its_last() {
        let instruction = DecodedInstruction::builder()
            .typed(
                TypedInstruction::builder()
                    .length(InstructionLength::new(3).unwrap())
                    .build(),
            )
            .mnemonic(Mnemonic::new("mov").unwrap())
            .operands(Vec::new())
            .build();
        let instructions = BTreeMap::from([(VirtualAddress::new(10), instruction)]);
        for (start, overlapping) in [(5, false), (6, false), (7, true), (12, true), (13, false)] {
            assert_eq!(
                overlaps(&instructions, VirtualAddress::new(start), 4),
                overlapping,
                "{start}"
            );
        }
    }

    #[test]
    fn every_overlapping_instruction_interior_is_checked_without_rejecting_boundaries() {
        let instruction = |length| {
            DecodedInstruction::builder()
                .typed(
                    TypedInstruction::builder()
                        .length(InstructionLength::new(length).unwrap())
                        .build(),
                )
                .mnemonic(Mnemonic::new("mov").unwrap())
                .operands(Vec::new())
                .build()
        };
        let instructions = BTreeMap::from([
            (VirtualAddress::new(0), instruction(5)),
            (VirtualAddress::new(2), instruction(1)),
        ]);
        assert!(!contains_interior(&instructions, VirtualAddress::new(0)));
        for address in 1..5 {
            assert!(contains_interior(
                &instructions,
                VirtualAddress::new(address)
            ));
        }
        assert!(!contains_interior(&instructions, VirtualAddress::new(5)));
        let instructions = BTreeMap::from([(VirtualAddress::new(u64::MAX - 5), instruction(5))]);
        assert!(!contains_interior(
            &instructions,
            VirtualAddress::new(u64::MAX - 5)
        ));
        assert!(contains_interior(
            &instructions,
            VirtualAddress::new(u64::MAX - 1)
        ));
        assert!(!contains_interior(
            &instructions,
            VirtualAddress::new(u64::MAX)
        ));
    }
}
