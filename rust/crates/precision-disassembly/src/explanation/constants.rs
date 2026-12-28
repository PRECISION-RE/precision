//! x86 instruction format: <https://www.intel.com/content/dam/support/us/en/documents/processors/pentium4/sb/25366621.pdf>.

use super::sized_form::SizedForm;
use super::sized_operand::SizedOperand;

/// Groups of condition suffixes the manual lists as synonyms, such as `ne` and `nz` for "not equal".
pub(super) const CONDITION_SYNONYMS: [&[&str]; 16] = [
    &["o"],
    &["no"],
    &["b", "c", "nae"],
    &["nb", "ae", "nc"],
    &["z", "e"],
    &["nz", "ne"],
    &["be", "na"],
    &["nbe", "a"],
    &["s"],
    &["ns"],
    &["p", "pe"],
    &["np", "po"],
    &["l", "nge"],
    &["nl", "ge"],
    &["le", "ng"],
    &["nle", "g"],
];

/// Groups of suffixes of the loop instructions that the manual lists as synonyms.
pub(super) const LOOP_SYNONYMS: [&[&str]; 2] = [&["e", "z"], &["ne", "nz"]];

/// Mnemonic stems that take a condition suffix: conditional jumps, byte sets and conditional moves.
pub(super) const CONDITIONAL_STEMS: [&str; 3] = ["j", "set", "cmov"];

/// Mnemonic stem of the loop instructions.
pub(super) const LOOP_STEM: &str = "loop";

/// The string instructions, the flag-stack instructions and the table lookup, with the size letters of their forms.
pub(super) const SIZED_FORMS: [SizedForm; 17] = [
    SizedForm {
        opcode: 0x6C,
        base: "ins",
        operand: SizedOperand::Byte,
    },
    SizedForm {
        opcode: 0x6D,
        base: "ins",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0x6E,
        base: "outs",
        operand: SizedOperand::Byte,
    },
    SizedForm {
        opcode: 0x6F,
        base: "outs",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0x9C,
        base: "pushf",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0x9D,
        base: "popf",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0xA4,
        base: "movs",
        operand: SizedOperand::Byte,
    },
    SizedForm {
        opcode: 0xA5,
        base: "movs",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0xA6,
        base: "cmps",
        operand: SizedOperand::Byte,
    },
    SizedForm {
        opcode: 0xA7,
        base: "cmps",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0xAA,
        base: "stos",
        operand: SizedOperand::Byte,
    },
    SizedForm {
        opcode: 0xAB,
        base: "stos",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0xAC,
        base: "lods",
        operand: SizedOperand::Byte,
    },
    SizedForm {
        opcode: 0xAD,
        base: "lods",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0xAE,
        base: "scas",
        operand: SizedOperand::Byte,
    },
    SizedForm {
        opcode: 0xAF,
        base: "scas",
        operand: SizedOperand::OperandSize,
    },
    SizedForm {
        opcode: 0xD7,
        base: "xlat",
        operand: SizedOperand::Byte,
    },
];

/// Opcode of `INT3`.
pub(super) const BREAKPOINT_OPCODE: u8 = 0xCC;

/// Opcode of `INT1`.
pub(super) const ICEBP_OPCODE: u8 = 0xF1;

/// Opcode of the direct far call, `9A cp`.
pub(super) const DIRECT_FAR_CALL_OPCODE: u8 = 0x9A;

/// Opcode of the group whose reg fields 3 and 5 are the indirect far call and the indirect far jump.
pub(super) const GROUP_5_OPCODE: u8 = 0xFF;

/// The reg field of the indirect far call in group 5.
pub(super) const FAR_CALL_REG: u8 = 3;

/// The reg field of the indirect far jump in group 5.
pub(super) const FAR_JUMP_REG: u8 = 5;

/// The second opcode bytes of the two-byte map that the manual leaves as reserved hint NOPs: `0F 19` to `0F 1E`.
pub(super) const RESERVED_HINT_NOPS: std::ops::RangeInclusive<u8> = 0x19..=0x1E;

/// The LOCK prefix, valid only on supported memory-destination read-modify-write forms.
pub(super) const LOCK_PREFIX: u8 = 0xF0;

/// Segment override prefixes, reserved on branches outside defined conditional hints.
pub(super) const SEGMENT_OVERRIDE_PREFIXES: [u8; 6] = [0x2E, 0x36, 0x3E, 0x26, 0x64, 0x65];

/// Prefix groups from Intel instruction format section 2.1.1, with at most one member each.
pub(super) const LEGACY_PREFIX_GROUPS: [&[u8]; 4] = [
    &[LOCK_PREFIX, 0xF2, 0xF3],
    &SEGMENT_OVERRIDE_PREFIXES,
    &[OPERAND_SIZE_PREFIX],
    &[ADDRESS_SIZE_PREFIX],
];

/// The address-size override, defined for memory addressing.
pub(super) const ADDRESS_SIZE_PREFIX: u8 = 0x67;

/// The operand-size override prefix, which switches a 32-bit operand to 16 bits.
pub(super) const OPERAND_SIZE_PREFIX: u8 = 0x66;

/// First byte of the two-byte opcode map.
pub(super) const TWO_BYTE_ESCAPE: u8 = 0x0F;

/// Bit offset of the register field in a `ModRM` byte.
pub(super) const MODRM_REGISTER_SHIFT: u32 = 3;

/// Bit mask of the register field after shifting a `ModRM` byte.
pub(super) const MODRM_REGISTER_MASK: u8 = 0b111;

/// Bit mask of the addressing form in a `ModRM` byte.
pub(super) const MODRM_ADDRESSING_MASK: u8 = 0b1100_0000;

/// Addressing form that selects a register rather than memory.
pub(super) const MODRM_REGISTER_ADDRESSING: u8 = 0b1100_0000;

/// Opcode of the group-1 arithmetic alias in 32-bit mode.
pub(super) const GROUP_1_ALIAS_OPCODE: u8 = 0x82;

/// Group-1 CMP selector, whose destination is read without modification.
pub(super) const GROUP_1_COMPARE_REGISTER: u8 = 7;

/// Opcode of the direct far jump in 32-bit mode.
pub(super) const DIRECT_FAR_JUMP_OPCODE: u8 = 0xEA;

/// Opcode of the move of an immediate to a byte operand, defined for register field zero.
pub(super) const MOVE_IMMEDIATE_BYTE_OPCODE: u8 = 0xC6;

/// The `ModRM` byte of XABORT, the defined nonzero register selector for opcode C6.
pub(super) const TRANSACTION_ABORT_MODRM: u8 = 0xF8;

/// The size letter of an operand of 8 bits.
pub(super) const BYTE_LETTER: &str = "b";

/// The size letter of an operand of 16 bits.
pub(super) const WORD_LETTER: &str = "w";

/// The size letter of an operand of 32 bits.
pub(super) const DOUBLE_WORD_LETTER: &str = "d";
