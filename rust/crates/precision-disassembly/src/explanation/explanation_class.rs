use std::fmt;

/// Why two decoders differ at a position, as a rule of the explanation explains it.
///
/// Every class stands for a difference the Intel Software Developer's Manual accounts for. A rule applies only
/// when the bytes and the two verdicts have the exact shape the class names, so a difference that merely resembles
/// one stays unexplained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ExplanationClass {
    /// The two mnemonics name one condition under the synonyms the manual lists, such as `jne` and `jnz`.
    ConditionCodeSynonym,
    /// One decoder writes the operand size into the mnemonic of a string, flag-stack or table instruction
    /// (`movsd`, `pushfd`, `xlatb`) and the other writes the generic form (`movs`, `pushf`, `xlat`).
    OperandSizeForm,
    /// One decoder gives the fixed interrupts their own mnemonic (`int3`, `int1`) and the other writes `int`.
    InterruptForm,
    /// One decoder names the reserved hint-NOP opcodes `reservednop` and the other writes `nop`.
    ReservedHintNop,
    /// One decoder writes the far forms of call and jump as `call` and `jmp` and the other as `callf` and `jmpf`.
    FarBranchForm,
    /// The manual defines the encoding in 32-bit mode and one decoder gives no instruction for it.
    RefusedDefinedEncoding,
    /// The manual defines no instruction for the encoding and one decoder gives one.
    AcceptedUndefinedEncoding,
}

impl ExplanationClass {
    /// Every class, in declaration order.
    pub const ALL: [Self; 7] = [
        Self::ConditionCodeSynonym,
        Self::OperandSizeForm,
        Self::InterruptForm,
        Self::ReservedHintNop,
        Self::FarBranchForm,
        Self::RefusedDefinedEncoding,
        Self::AcceptedUndefinedEncoding,
    ];

    /// Kebab-case name of the class, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ConditionCodeSynonym => "condition-code-synonym",
            Self::OperandSizeForm => "operand-size-form",
            Self::InterruptForm => "interrupt-form",
            Self::ReservedHintNop => "reserved-hint-nop",
            Self::FarBranchForm => "far-branch-form",
            Self::RefusedDefinedEncoding => "refused-defined-encoding",
            Self::AcceptedUndefinedEncoding => "accepted-undefined-encoding",
        }
    }
}

impl fmt::Display for ExplanationClass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
