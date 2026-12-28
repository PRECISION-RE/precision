/// Actual original debug-section layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeViewFormat {
    /// C7 direct symbol stream.
    C7,
    /// C11 direct symbol stream with historical record kinds.
    C11,
    /// C13 typed debug subsections.
    C13,
}

impl CodeViewFormat {
    const C7_SIGNATURE: u32 = 1;
    const C11_SIGNATURE: u32 = 2;
    const C13_SIGNATURE: u32 = 4;

    pub(super) const fn from_signature(signature: u32) -> Option<Self> {
        match signature {
            Self::C7_SIGNATURE => Some(Self::C7),
            Self::C11_SIGNATURE => Some(Self::C11),
            Self::C13_SIGNATURE => Some(Self::C13),
            _ => None,
        }
    }
}
