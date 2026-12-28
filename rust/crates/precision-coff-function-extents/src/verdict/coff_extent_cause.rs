use object::SectionIndex;
use precision_coff::CoffSectionOffset;

use crate::UndecodedTable;
use precision_coff_flow::CoffFlowIssue;

/// A fact that refuses qualification, or a coverage limit that is reported beside a qualified extent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoffExtentCause {
    /// The section holds more than one declared root, so no single root owns its bytes.
    NotSoleRoot {
        /// Number of declared roots in the section.
        roots: usize,
    },
    /// The declaring section carries no executable characteristic.
    NonExecutableSection,
    /// The declaring section has no original backing bytes.
    UnbackedSection,
    /// The section has no bytes, so no function body can be formed.
    EmptySection,
    /// The walk from the declared entry met a conflict at this offset.
    Conflict {
        /// Section offset that carries the conflict.
        offset: CoffSectionOffset,
        /// Typed walk fact that conflicts with the extent.
        issue: CoffFlowIssue,
    },
    /// The walk left a fact unresolved at this offset, which limits coverage without refusing the owner.
    LowerBound {
        /// Section offset that carries the unresolved fact.
        offset: CoffSectionOffset,
        /// Typed walk fact, or `None` for an exit whose destination is unresolved.
        issue: Option<CoffFlowIssue>,
    },
    /// An original address reference into the section names a destination the walk did not reach.
    UnreachedReference {
        /// Original one-based section that holds the reference field.
        source: SectionIndex,
        /// Physical ordinal of the reference relocation.
        ordinal: usize,
        /// Section offset that the reference names inside the declaring section.
        target: CoffSectionOffset,
    },
    /// A declared root lies inside the valid `CodeView` span of another root, so it is not a top-level root.
    NestedDeclaredRoot {
        /// Section offset of the entry of the root whose span contains this one.
        owner: CoffSectionOffset,
    },
    /// Bytes of the section lie outside every valid declared span, no walk reaches them.
    ///
    /// No padding proof covers them.
    UnclaimedSectionBytes {
        /// Section offset of the first byte outside every declared span that no padding proof covers.
        offset: CoffSectionOffset,
    },
    /// No instruction of the root's own walk was reached, so no body can be formed.
    NoReachedCode {
        /// Section offset of the declared entry.
        entry: CoffSectionOffset,
    },
    /// A scope table that the root's code names did not decode, so its exception entries are unverified.
    UndecodedScopeTable {
        /// Original one-based section that holds the table.
        source: SectionIndex,
        /// Section offset where the table begins.
        table: CoffSectionOffset,
        /// The decoder refusal of the table, whose own source chain names its cause.
        cause: UndecodedTable,
    },
    /// An associated section without a decoded scope table names an exception entry that only the broad rule reads.
    UnverifiedExceptionEntry {
        /// Original one-based section whose references the broad rule read.
        source: SectionIndex,
    },
    /// A reference from a decoded scope table names a destination that none of its records names.
    ExceptionEntryDisagreement {
        /// Original one-based section that holds the reference field.
        source: SectionIndex,
        /// Physical ordinal of the reference relocation.
        ordinal: usize,
        /// Section offset of the destination the reference names.
        target: CoffSectionOffset,
    },
    /// A reference whose destination could not be evaluated may name the declaring section.
    UnevaluatedReference {
        /// Original one-based section that holds the reference field.
        source: SectionIndex,
        /// Physical ordinal of the reference relocation.
        ordinal: usize,
    },
    /// A writable table that the walk reads is covered by an external symbol, which another object may rewrite.
    ExternalCoveringSymbol {
        /// Original one-based section that holds the table.
        section: SectionIndex,
        /// Section offset where the table starts.
        table: CoffSectionOffset,
    },
    /// A dispatch table ends at a four-byte field of another relocation type, so its extent is not complete.
    ForeignFieldTableEnd {
        /// Original one-based section that holds the table.
        section: SectionIndex,
        /// Section offset where the table starts.
        table: CoffSectionOffset,
    },
    /// A writable table that the walk reads is also named by another reference, which may rewrite its entries.
    MutableDispatchTable {
        /// Original one-based section that holds the other reference field.
        source: SectionIndex,
        /// Physical ordinal of the other reference relocation.
        ordinal: usize,
        /// Original one-based section of the writable table.
        section: SectionIndex,
        /// Section offset of the table span that the walk reads.
        table: CoffSectionOffset,
    },
}
