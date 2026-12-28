use precision_binary_model::{ByteCount, FileOffset};
use precision_pass_host::PassStop;

/// Original `CodeView` framing or interpretation refusal.
#[derive(Debug, thiserror::Error)]
pub enum CodeViewReadError {
    /// The complete input span exceeds the file-offset domain.
    #[error("CodeView span at {offset:?} overflows size {size:?}")]
    SpanOverflow {
        /// Original span start.
        offset: FileOffset,
        /// Original span length.
        size: ByteCount,
    },
    /// The complete original procedure location field is not backed.
    #[error("CodeView procedure location field at {offset:?} lacks {size:?} bytes")]
    ProcedureLocationField {
        /// Original field start.
        offset: FileOffset,
        /// Complete required encoded width.
        size: ByteCount,
    },
    /// The complete signature is not backed.
    #[error("CodeView signature at {offset:?} could not be read")]
    Signature {
        /// Original section start.
        offset: FileOffset,
        /// Maintained parser cause.
        #[source]
        source: ms_codeview::parser::ParserError,
    },
    /// The original section uses an unqualified signature.
    #[error("CodeView signature {signature} is unsupported")]
    UnsupportedSignature {
        /// Complete original discriminator.
        signature: u32,
    },
    /// A complete subsection header is not backed.
    #[error("CodeView subsection header at {offset:?} could not be read")]
    SubsectionHeader {
        /// Original header start.
        offset: FileOffset,
        /// Maintained parser cause.
        #[source]
        source: ms_codeview::parser::ParserError,
    },
    /// A complete declared subsection payload is not backed.
    #[error("CodeView subsection at {offset:?} lacks {size:?} payload")]
    SubsectionPayload {
        /// Original header start.
        offset: FileOffset,
        /// Original payload length.
        size: ByteCount,
        /// Maintained parser cause.
        #[source]
        source: ms_codeview::parser::ParserError,
    },
    /// Required subsection alignment bytes are absent.
    #[error("CodeView subsection at {offset:?} lacks {size:?} alignment")]
    SubsectionPadding {
        /// Original header start.
        offset: FileOffset,
        /// Required alignment length.
        size: ByteCount,
        /// Maintained parser cause.
        #[source]
        source: ms_codeview::parser::ParserError,
    },
    /// A complete symbol header is not backed.
    #[error("CodeView symbol header at {offset:?} could not be read")]
    SymbolHeader {
        /// Original header start.
        offset: FileOffset,
        /// Maintained parser cause.
        #[source]
        source: ms_codeview::parser::ParserError,
    },
    /// The declared symbol length omits its required kind field.
    #[error("CodeView symbol at {offset:?} declares invalid length {length}")]
    SymbolLength {
        /// Original header start.
        offset: FileOffset,
        /// Original length, excluding its own field.
        length: u16,
    },
    /// A complete symbol payload is not backed.
    #[error("CodeView symbol at {offset:?} lacks {size:?} payload")]
    SymbolPayload {
        /// Original header start.
        offset: FileOffset,
        /// Original payload length.
        size: ByteCount,
        /// Maintained parser cause.
        #[source]
        source: ms_codeview::parser::ParserError,
    },
    /// A recognized procedure kind has no qualified fixed-layout adapter.
    #[error("CodeView procedure {kind:?} at {offset:?} is unsupported")]
    UnsupportedProcedure {
        /// Original record start.
        offset: FileOffset,
        /// Original symbol kind.
        kind: ms_codeview::syms::SymKind,
    },
    /// The complete original procedure fixed fields are not backed.
    #[error("CodeView procedure {kind:?} at {offset:?} lacks fixed fields")]
    ProcedureFields {
        /// Original record start.
        offset: FileOffset,
        /// Original symbol kind.
        kind: ms_codeview::syms::SymKind,
        /// Maintained parser cause.
        #[source]
        source: ms_codeview::parser::ParserError,
    },
    /// The maintained original name parser refuses its bounded field.
    #[error("CodeView procedure {kind:?} at {offset:?} has an unreadable name")]
    ProcedureName {
        /// Original record start.
        offset: FileOffset,
        /// Original symbol kind.
        kind: ms_codeview::syms::SymKind,
        /// Maintained parser cause.
        #[source]
        source: ms_codeview::parser::ParserError,
    },
    /// Original cumulative resource or deadline refusal.
    #[error("CodeView reading stopped")]
    Stopped(#[from] PassStop),
}
