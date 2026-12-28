/// Why the base relocation block cannot be consumed without losing part of its input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(in crate::directories) enum RelocationBlockError {
    #[error("only {available} bytes remain for the relocation block header")]
    Header { available: usize },
    #[error("the {size}-byte relocation block leaves no space for an entry")]
    TooShort { size: u32 },
    #[error("the relocation block declares {size} bytes but only {available} remain")]
    Truncated { size: u32, available: usize },
    #[error("the {size}-byte relocation block ends partway through an entry")]
    PartialWord { size: u32 },
    #[error("the relocation at page {page:#x} and offset {offset:#x} overflows a relative address")]
    AddressOverflow { page: u32, offset: u16 },
}
