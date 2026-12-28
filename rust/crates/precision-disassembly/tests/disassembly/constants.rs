/// String and flag instruction cases: opcode, generic mnemonic and operand-size behavior.
///
/// Sized forms follow the mode; byte forms remain fixed.
pub(crate) const STRING_AND_FLAG_FORMS: [(u8, &str, bool); 17] = [
    (0x6C, "ins", false),
    (0x6D, "ins", true),
    (0x6E, "outs", false),
    (0x6F, "outs", true),
    (0x9C, "pushf", true),
    (0x9D, "popf", true),
    (0xA4, "movs", false),
    (0xA5, "movs", true),
    (0xA6, "cmps", false),
    (0xA7, "cmps", true),
    (0xAA, "stos", false),
    (0xAB, "stos", true),
    (0xAC, "lods", false),
    (0xAD, "lods", true),
    (0xAE, "scas", false),
    (0xAF, "scas", true),
    (0xD7, "xlat", false),
];
