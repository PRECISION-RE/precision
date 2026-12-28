use super::constants::FUNCTION_TYPE;

/// One primary symbol of a fixture object.
#[derive(Debug, Clone, Copy)]
pub enum FixtureSymbol {
    /// A defined local data label without a function type or auxiliary.
    Label {
        /// Raw section number, one-based for defined symbols.
        section: i16,
        /// Section-relative value.
        value: u32,
    },
    /// A defined external data label without a function type or auxiliary, which other objects may name.
    ExternalLabel {
        /// Raw section number, one-based for defined symbols.
        section: i16,
        /// Section-relative value.
        value: u32,
    },
    /// A defined symbol of function type, with no auxiliary record.
    FunctionTyped {
        /// Raw section number, one-based for defined symbols.
        section: i16,
        /// Section-relative value.
        value: u32,
    },
    /// A defined function symbol with its function auxiliary record of the given size.
    FunctionWithAuxiliary {
        /// Raw section number, one-based for defined symbols.
        section: i16,
        /// Section-relative value.
        value: u32,
        /// Declared function size of the auxiliary record.
        size: u32,
    },
    /// The section definition of a section, associative to another section when `association` is set.
    SectionDefinition {
        /// Raw section number of the section that this definition describes.
        section: i16,
        /// Raw section number of the section this one is associative to, when its selection is associative.
        association: Option<i16>,
    },
}

impl FixtureSymbol {
    /// Raw section number and section-relative value of the symbol.
    pub(super) fn place(&self) -> (i16, u32) {
        match *self {
            Self::Label { section, value }
            | Self::ExternalLabel { section, value }
            | Self::FunctionTyped { section, value }
            | Self::FunctionWithAuxiliary { section, value, .. } => (section, value),
            Self::SectionDefinition { section, .. } => (section, 0),
        }
    }

    /// Raw type and auxiliary record count of the symbol.
    pub(super) fn typing(&self) -> (u16, u8) {
        match self {
            Self::Label { .. } | Self::ExternalLabel { .. } => (0, 0),
            Self::FunctionTyped { .. } => (FUNCTION_TYPE, 0),
            Self::FunctionWithAuxiliary { .. } => (FUNCTION_TYPE, 1),
            Self::SectionDefinition { .. } => (0, 1),
        }
    }
}
