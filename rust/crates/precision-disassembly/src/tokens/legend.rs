/// What a token of the disassembly document is.
///
/// The discriminant order is the order of the legend's token types, which clients index by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenType {
    /// The address that starts a line.
    Address,
    /// The mnemonic of an instruction.
    Mnemonic,
    /// A register operand.
    Register,
    /// An immediate operand.
    Immediate,
    /// A memory operand.
    Memory,
    /// The target of a branch, a call or a jump.
    BranchTarget,
    /// A byte that starts no instruction.
    Invalid,
}

impl TokenType {
    /// Every token type, in legend order.
    pub const ALL: [Self; 7] = [
        Self::Address,
        Self::Mnemonic,
        Self::Register,
        Self::Immediate,
        Self::Memory,
        Self::BranchTarget,
        Self::Invalid,
    ];

    /// Index of the type in the legend.
    #[must_use]
    pub const fn index(self) -> u32 {
        match self {
            Self::Address => 0,
            Self::Mnemonic => 1,
            Self::Register => 2,
            Self::Immediate => 3,
            Self::Memory => 4,
            Self::BranchTarget => 5,
            Self::Invalid => 6,
        }
    }

    /// Name of the type in the legend, in the camel case LSP clients expect.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::Mnemonic => "mnemonic",
            Self::Register => "register",
            Self::Immediate => "immediate",
            Self::Memory => "memory",
            Self::BranchTarget => "branchTarget",
            Self::Invalid => "invalid",
        }
    }
}

/// The legend of the semantic tokens of a disassembly document: the names the token type indexes stand for.
///
/// The document defines no token modifier, so every token carries the empty modifier set.
#[derive(Debug, Clone, Copy)]
pub struct TokenLegend;

impl TokenLegend {
    /// The token type names, indexed by [`TokenType::index`].
    #[must_use]
    pub fn token_types() -> Vec<&'static str> {
        TokenType::ALL.iter().map(|kind| kind.name()).collect()
    }

    /// The token modifier names, indexed by bit; none are defined.
    #[must_use]
    pub const fn token_modifiers() -> [&'static str; 0] {
        []
    }
}
