use object::SectionIndex;
use precision_codeview_coff::CodeViewCoffReadError;

/// A `CodeView` record that could not be admitted, kept with its section and its typed source chain.
///
/// An undefined target is its own outcome, apart from the refusals of the section, its procedures and their locations.
#[derive(Debug, thiserror::Error)]
pub enum CoffCodeViewRefusal {
    /// The `CodeView` symbol section could not be admitted.
    #[error("CodeView symbol section {section:?} could not be admitted")]
    Section {
        /// Original one-based section that holds the refused records.
        section: SectionIndex,
        /// Typed refusal of the section reader, with its source chain.
        #[source]
        source: CodeViewCoffReadError,
    },
    /// A procedure record could not be admitted.
    #[error("CodeView procedure of section {section:?} could not be admitted")]
    Procedure {
        /// Original one-based section that holds the refused procedure.
        section: SectionIndex,
        /// Typed refusal of the procedure reader, with its source chain.
        #[source]
        source: CodeViewCoffReadError,
    },
    /// The location of a procedure could not be admitted.
    #[error("CodeView location of a procedure in section {section:?} could not be admitted")]
    Location {
        /// Original one-based section that holds the refused location.
        section: SectionIndex,
        /// Typed refusal of the location reader, with its source chain.
        #[source]
        source: CodeViewCoffReadError,
    },
    /// A located procedure names a symbol that the object does not define.
    #[error("CodeView procedure in section {section:?} names an undefined target")]
    UndefinedTarget {
        /// Original one-based section that holds the procedure.
        section: SectionIndex,
        /// Typed refusal of the code span, with its source chain.
        #[source]
        source: CodeViewCoffReadError,
    },
}

impl CoffCodeViewRefusal {
    /// The original one-based section that holds the refused record.
    #[must_use]
    pub const fn section(&self) -> SectionIndex {
        match self {
            Self::Section { section, .. }
            | Self::Procedure { section, .. }
            | Self::Location { section, .. }
            | Self::UndefinedTarget { section, .. } => *section,
        }
    }
}
