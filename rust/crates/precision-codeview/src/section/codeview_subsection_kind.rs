/// Raw C13 subsection discriminator, preserving the ignore flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeViewSubsectionKind(pub u32);

impl CodeViewSubsectionKind {
    /// Native symbol subsection kind from Microsoft's `CodeView` definitions.
    pub const SYMBOLS: Self = Self(0xf1);
    /// Native flag disabling interpretation of a subsection's contents.
    pub const IGNORE: u32 = 0x8000_0000;

    /// Whether the original producer marked these contents for exclusion.
    pub const fn is_ignored(self) -> bool {
        self.0 & Self::IGNORE != 0
    }
}
