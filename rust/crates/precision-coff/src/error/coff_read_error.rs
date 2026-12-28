use object::SymbolIndex;
use precision_pass_host::PassStop;

/// Exact raw-reader stage and original malformed-input or pass refusal.
#[derive(Debug, thiserror::Error)]
pub enum CoffReadError {
    /// The maintained format classifier cannot read the supplied header.
    #[error("the material format could not be read")]
    Format(#[source] object::read::Error),
    /// The classified input is not a COFF object or short import.
    #[error("the material has unsupported format {kind:?}")]
    UnsupportedFormat {
        /// Actual maintained format classification.
        kind: object::FileKind,
    },
    /// The object header, section table or symbol table is malformed.
    #[error("the COFF object could not be read")]
    Object(#[source] object::read::Error),
    /// The declared symbol count disagrees with the maintained reader's backed table.
    #[error("the COFF header declares {declared} symbols but backs {backed} records")]
    SymbolTableCount {
        /// Original header count, including auxiliary records.
        declared: u32,
        /// Actual backed record count.
        backed: usize,
    },
    /// The short import declaration is malformed.
    #[error("the COFF short import could not be read")]
    Import(#[source] object::read::Error),
    /// The requested raw table index is absent from this object.
    #[error("COFF symbol index {index:?} does not exist")]
    SymbolIndex {
        /// Requested original raw table index.
        index: SymbolIndex,
    },
    /// The requested raw table index denotes an auxiliary record.
    #[error("COFF symbol index {index:?} denotes an auxiliary record")]
    SymbolAuxiliary {
        /// Requested original raw table index.
        index: SymbolIndex,
    },
    /// A primary symbol cannot be read at its original table index.
    #[error("COFF symbol {index:?} could not be read")]
    Symbol {
        /// Original raw table index.
        index: SymbolIndex,
        /// Native symbol-table failure.
        #[source]
        source: object::read::Error,
    },
    /// Declared auxiliary records extend beyond the original table.
    #[error("COFF symbol {index:?} declares {auxiliary} auxiliaries in {records} records")]
    AuxiliarySpan {
        /// Original primary-symbol index.
        index: SymbolIndex,
        /// Declared auxiliary count.
        auxiliary: u8,
        /// Complete raw table record count.
        records: usize,
    },
    /// A symbol record's positional byte span cannot be represented in the address domain.
    #[error("COFF symbol {index:?} record span overflows")]
    SymbolSpanOverflow {
        /// Original primary-symbol index.
        index: SymbolIndex,
    },
    /// A symbol record's positional byte span is not backed by the original bytes.
    #[error("COFF symbol {index:?} has no complete backed record span")]
    SymbolSpanUnbacked {
        /// Original primary-symbol index.
        index: SymbolIndex,
    },
    /// A name's original string-table offset is not backed and terminated.
    #[error("COFF symbol {index:?} has invalid string-table offset {offset}")]
    Name {
        /// Original primary-symbol index.
        index: SymbolIndex,
        /// Original string-table-relative offset.
        offset: u32,
    },
    /// A declared function auxiliary has an unsupported physical record count.
    #[error("COFF function {index:?} declares {auxiliary} auxiliary records")]
    FunctionAuxiliaryCount {
        /// Original primary-symbol index.
        index: SymbolIndex,
        /// Complete original declared auxiliary count.
        auxiliary: u8,
    },
    /// A native function-definition auxiliary layout cannot be read.
    #[error("COFF function {index:?} auxiliary could not be read")]
    FunctionAuxiliary {
        /// Original primary-symbol index.
        index: SymbolIndex,
        /// Native auxiliary-reader failure.
        #[source]
        source: object::read::Error,
    },
    /// A recognized section symbol declares multiple auxiliary records.
    #[error("COFF section symbol {index:?} declares {auxiliary} auxiliary records")]
    SectionAuxiliaryCount {
        /// Original primary-symbol index.
        index: SymbolIndex,
        /// Complete original declared auxiliary count.
        auxiliary: u8,
    },
    /// A native section-definition auxiliary layout cannot be read.
    #[error("COFF section symbol {index:?} auxiliary could not be read")]
    SectionAuxiliary {
        /// Original primary-symbol index.
        index: SymbolIndex,
        /// Native auxiliary-reader failure.
        #[source]
        source: object::read::Error,
    },
    /// An original association number exceeds the host index domain.
    #[error("COFF section symbol {index:?} association {number} exceeds the host index domain")]
    SectionAssociationDomain {
        /// Original primary-symbol index.
        index: SymbolIndex,
        /// Complete original declared association number.
        number: u32,
    },
    /// Existing cumulative resource or cooperative deadline refusal.
    #[error("COFF reading stopped")]
    Stopped(#[from] PassStop),
    /// The requested section index is not in this object.
    #[error("COFF section {section:?} does not exist")]
    SectionIndex {
        /// Original one-based section index.
        section: object::SectionIndex,
    },
    /// A native section-name interpretation fails.
    #[error("COFF section {section:?} has an invalid name")]
    SectionName {
        /// Original one-based section index.
        section: object::SectionIndex,
        /// Native name-parser cause.
        #[source]
        source: object::read::Error,
    },
    /// A section name references the string-table size prefix.
    #[error("COFF section {section:?} names string-table offset {offset}")]
    SectionNamePrefix {
        /// Original section index.
        section: object::SectionIndex,
        /// Original string-table-relative offset.
        offset: u32,
    },
    /// Initialized section data has no original file pointer.
    #[error("COFF section {section:?} declares data without a file pointer")]
    SectionPointer {
        /// Original section index.
        section: object::SectionIndex,
    },
    /// The complete declared section span is not backed.
    #[error("COFF section {section:?} has truncated data")]
    SectionBacking {
        /// Original section index.
        section: object::SectionIndex,
    },
    /// Relocation records have no declared table pointer.
    #[error("COFF section {section:?} has relocations without a table pointer")]
    RelocationPointer {
        /// Original section index.
        section: object::SectionIndex,
    },
    /// The maintained raw relocation table parser fails.
    #[error("COFF section {section:?} has an invalid relocation table")]
    RelocationTable {
        /// Original section index.
        section: object::SectionIndex,
        /// Native table-parser cause.
        #[source]
        source: object::read::Error,
    },
    /// The overflow flag disagrees with the original short count.
    #[error("COFF section {section:?} has overflow flag with count {count}")]
    RelocationOverflowHeader {
        /// Original section index.
        section: object::SectionIndex,
        /// Original short count.
        count: u16,
    },
    /// The complete overflow count record is not backed.
    #[error("COFF section {section:?} lacks overflow metadata at {offset}")]
    RelocationOverflowBacking {
        /// Original section index.
        section: object::SectionIndex,
        /// Original table pointer.
        offset: u32,
    },
    /// Overflow metadata declares a nonzero symbol index.
    #[error("COFF section {section:?} overflow metadata declares symbol {symbol}")]
    RelocationOverflowSymbol {
        /// Original section index.
        section: object::SectionIndex,
        /// Original metadata symbol index.
        symbol: u32,
    },
    /// Overflow metadata declares a nonzero relocation type.
    #[error("COFF section {section:?} overflow metadata declares type {typ:?}")]
    RelocationOverflowType {
        /// Original section index.
        section: object::SectionIndex,
        /// Original metadata type.
        typ: object::pe::RelocationType,
    },
    /// The physical relocation ordinal exceeds its host index domain.
    #[error("COFF section {section:?} relocation index {index} overflows its ordinal")]
    RelocationOrdinalOverflow {
        /// Original section index.
        section: object::SectionIndex,
        /// Original logical cursor index.
        index: usize,
    },
    /// A physical relocation address exceeds its representable domain.
    #[error("COFF section {section:?} relocation {ordinal} overflows pointer {offset}")]
    RelocationOffsetOverflow {
        /// Original section index.
        section: object::SectionIndex,
        /// Original physical ordinal.
        ordinal: usize,
        /// Original table pointer.
        offset: u32,
    },
    /// A relocation refers outside the complete raw symbol table.
    #[error("COFF relocation in {section:?} refers to absent symbol {symbol:?}")]
    RelocationSymbolAbsent {
        /// Original section index.
        section: object::SectionIndex,
        /// Original target index.
        symbol: SymbolIndex,
    },
    /// A relocation points at an auxiliary record instead of a primary symbol.
    #[error("COFF relocation in {section:?} refers to auxiliary symbol {symbol:?}")]
    RelocationAuxiliaryTarget {
        /// Original section index.
        section: object::SectionIndex,
        /// Original target index.
        symbol: SymbolIndex,
    },
    /// A known encoded field does not fit the complete backed section.
    #[error("COFF relocation field in {section:?} at {offset} lacks {width} bytes")]
    RelocationFieldBacking {
        /// Original section index.
        section: object::SectionIndex,
        /// Original section-relative offset.
        offset: u32,
        /// Required encoded field width.
        width: usize,
    },
}
