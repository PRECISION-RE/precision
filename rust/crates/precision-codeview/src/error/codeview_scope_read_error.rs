use ms_codeview::syms::SymKind;
use precision_binary_model::FileOffset;
use precision_pass_host::PassStop;

/// Sequential scope interpretation or original pass refusal.
#[derive(Debug, thiserror::Error)]
pub enum CodeViewScopeReadError {
    /// A closing record has no preceding open scope.
    #[error("CodeView scope end {kind:?} at {offset:?} has no opener")]
    UnexpectedEnd {
        /// Original closing-record position.
        offset: FileOffset,
        /// Original closing-record kind.
        kind: SymKind,
    },
    /// A dedicated closing kind does not match its actual opener.
    #[error(
        "CodeView scope {begin_kind:?} at {begin:?} has incompatible end {end_kind:?} at {end:?}"
    )]
    EndKind {
        /// Original opening-record position.
        begin: FileOffset,
        /// Original opening-record kind.
        begin_kind: SymKind,
        /// Original closing-record position.
        end: FileOffset,
        /// Original closing-record kind.
        end_kind: SymKind,
    },
    /// The supplied records finish while this scope remains open.
    #[error("CodeView scope {kind:?} at {offset:?} has no sequential end")]
    Unclosed {
        /// Original opening-record position.
        offset: FileOffset,
        /// Original opening-record kind.
        kind: SymKind,
    },
    /// The supplied original record positions do not increase.
    #[error("CodeView record at {offset:?} does not follow {previous:?}")]
    RecordOrder {
        /// Previously supplied original position.
        previous: FileOffset,
        /// Nonincreasing original position.
        offset: FileOffset,
    },
    /// The original cumulative ledger or deadline refuses the operation.
    #[error("CodeView scope interpretation stopped")]
    Stopped(#[from] PassStop),
}
