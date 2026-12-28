use crate::CoffSectionIndex;
use object::SymbolIndex;

/// Structural COMDAT association failure retaining its original source coordinates.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum CoffComdatIssue {
    /// A section declaration names an absent owning section.
    #[error("section declaration {symbol:?} names absent section {section:?}")]
    DefinitionSectionAbsent {
        /// Original declaration symbol.
        symbol: SymbolIndex,
        /// Original declared owning section.
        section: CoffSectionIndex,
    },
    /// COMDAT section has no recognized section declaration.
    #[error("COMDAT section {section:?} has no section definition")]
    MissingDefinition {
        /// Original owning section.
        section: CoffSectionIndex,
    },
    /// Multiple section declarations cannot establish one selection/association.
    #[error("section {section:?} has {count} section definitions")]
    DuplicateDefinition {
        /// Original owning section.
        section: CoffSectionIndex,
        /// Complete declaration count.
        count: usize,
    },
    /// COMDAT section declaration has a different name from the original header.
    #[error("COMDAT section {section:?} declaration {symbol:?} has a different section name")]
    DefinitionName {
        /// Original owning section.
        section: CoffSectionIndex,
        /// Original declaration symbol.
        symbol: SymbolIndex,
    },
    /// COMDAT declaration value is not zero.
    #[error("COMDAT section {section:?} declaration {symbol:?} has nonzero value {value}")]
    DefinitionValue {
        /// Original owning section.
        section: CoffSectionIndex,
        /// Original declaration symbol.
        symbol: SymbolIndex,
        /// Original declared section-relative value.
        value: u32,
    },
    /// Section declaration is not its first original owning-section symbol.
    #[error("COMDAT section {section:?} declaration {definition:?} follows symbol {first:?}")]
    DefinitionOrder {
        /// Original owning section.
        section: CoffSectionIndex,
        /// Actual declaration symbol.
        definition: SymbolIndex,
        /// First original owning-section symbol.
        first: SymbolIndex,
    },
    /// Raw COMDAT selection has no supported structural interpretation.
    #[error("COMDAT section {section:?} has unknown selection {selection:?}")]
    UnknownSelection {
        /// Original owning section.
        section: CoffSectionIndex,
        /// Complete raw selection discriminator.
        selection: object::pe::ComdatSelection,
    },
    /// A non-COMDAT section declares COMDAT selection metadata.
    #[error("non-COMDAT section {section:?} declares selection {selection:?}")]
    UnexpectedSelection {
        /// Original owning section.
        section: CoffSectionIndex,
        /// Complete raw selection discriminator.
        selection: object::pe::ComdatSelection,
    },
    /// An associative destination is absent, including section zero.
    #[error("COMDAT section {section:?} names absent parent {parent:?}")]
    ParentAbsent {
        /// Original associative section.
        section: CoffSectionIndex,
        /// Complete declared destination.
        parent: CoffSectionIndex,
    },
    /// An existing associative destination lacks the COMDAT section flag.
    #[error("COMDAT section {section:?} names non-COMDAT parent {parent:?}")]
    ParentNotComdat {
        /// Original associative section.
        section: CoffSectionIndex,
        /// Original destination section.
        parent: CoffSectionIndex,
    },
    /// Complete strongly connected group in the original association relation.
    #[error("COMDAT associations form a cycle through {sections:?}")]
    Cycle {
        /// All original cycle participants, sorted by section coordinate.
        sections: Vec<CoffSectionIndex>,
    },
}
