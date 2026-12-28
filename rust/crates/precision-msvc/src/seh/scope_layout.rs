use super::UnsupportedSehRuntime;
use super::constants::{
    SEH3_HANDLER_SYMBOL, SEH3_PROLOG_SYMBOL, SEH3_TOPMOST_TRY_LEVEL, SEH4_HANDLER_SYMBOL,
    SEH4_PROLOG_GS_SYMBOL, SEH4_PROLOG_SYMBOL, SEH4_TOPMOST_TRY_LEVEL,
};

/// Scope-table layout that a function's runtime symbol selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeLayout {
    /// Records of previous level, filter and handler, ended by the SEH3 terminal.
    Seh3,
    /// A cookie header followed by records, ended by the SEH4 terminal.
    Seh4,
}

impl ScopeLayout {
    /// The layout of the runtime symbol that a function references.
    ///
    /// # Errors
    /// [`UnsupportedSehRuntime`] when the symbol belongs to no layout this model decodes.
    pub fn from_runtime_symbol(symbol: &[u8]) -> Result<Self, UnsupportedSehRuntime> {
        if symbol == SEH3_HANDLER_SYMBOL || symbol == SEH3_PROLOG_SYMBOL {
            Ok(Self::Seh3)
        } else if symbol == SEH4_HANDLER_SYMBOL
            || symbol == SEH4_PROLOG_SYMBOL
            || symbol == SEH4_PROLOG_GS_SYMBOL
        {
            Ok(Self::Seh4)
        } else {
            Err(UnsupportedSehRuntime {
                symbol: String::from_utf8_lossy(symbol).into_owned(),
            })
        }
    }

    /// The terminal enclosing level of this layout's chain.
    #[must_use]
    pub const fn topmost_try_level(self) -> i32 {
        match self {
            Self::Seh3 => SEH3_TOPMOST_TRY_LEVEL,
            Self::Seh4 => SEH4_TOPMOST_TRY_LEVEL,
        }
    }
}
