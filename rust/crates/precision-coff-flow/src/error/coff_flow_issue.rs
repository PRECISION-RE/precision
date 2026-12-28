use precision_coff::CoffSectionOffset;
use precision_decoder::{ControlFlow, DecodeError, InstructionLength};

use crate::CoffTableUnresolved;

/// Inspectable reason a rooted instruction or destination remains unqualified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CoffFlowIssue {
    /// Native decoder refused the original bytes.
    #[error("original instruction could not be decoded")]
    Decode(#[source] DecodeError),
    /// A source-relative destination has no original backing.
    #[error("source destination {target} has no original section bytes")]
    UnbackedTarget {
        /// Original numerical section-relative destination.
        target: u64,
    },
    /// Destination overlaps an admitted instruction interior.
    #[error("source destination {target:?} is inside instruction {owner:?}")]
    InstructionInterior {
        /// Attempted source destination.
        target: CoffSectionOffset,
        /// Earlier admitted instruction start.
        owner: CoffSectionOffset,
    },
    /// A later decoded extent overlaps an earlier start.
    #[error("instruction extent overlaps admitted start {owner:?}")]
    InstructionOverlap {
        /// Conflicting original instruction start.
        owner: CoffSectionOffset,
    },
    /// Decoder declared an extent longer than the original bytes supplied.
    #[error("decoded length {length:?} exceeds original section backing")]
    TruncatedExtent {
        /// Actual declared instruction length.
        length: InstructionLength,
    },
    /// Decoder omitted flow semantics.
    #[error("decoder supplies no control-flow semantics")]
    UnknownControlFlow,
    /// Architectural destination needs state absent from the source object.
    #[error("transfer {flow:?} needs additional target state")]
    UnresolvedTransfer {
        /// Actual decoder-supplied transfer.
        flow: ControlFlow,
    },
    /// Original relocations prevent following a placeholder target.
    #[error("transfer {flow:?} depends on original relocations")]
    RelocatedTransfer {
        /// Actual decoder-supplied transfer before relocation.
        flow: ControlFlow,
    },
    /// Encoded field positions are absent.
    #[error("relocation correspondence needs encoded field positions")]
    UnknownByteFields,
    /// Decoder fields describe a different instruction extent.
    #[error("encoded fields and decoded instruction have different lengths")]
    InconsistentByteFields,
    /// Original field does not exactly match an encoded operand span.
    #[error("relocation {ordinal} does not match a complete encoded operand")]
    RelocationOperandMismatch {
        /// Original relocation table ordinal.
        ordinal: usize,
    },
    /// Unsupported field width cannot exclude an opcode overwrite.
    #[error("relocation {ordinal} has unknown write extent")]
    UnknownRelocationWidth {
        /// Original relocation table ordinal.
        ordinal: usize,
    },
    /// A dispatch table could not be bounded from the original relocations and symbols.
    #[error("dispatch table is unresolved")]
    UnresolvedTable {
        /// Typed reason the table segment could not be formed.
        #[source]
        cause: CoffTableUnresolved,
    },
    /// The index range of a dispatch addresses fields past the end of its table segment.
    #[error("index range of {count} entries leaves the table segment")]
    TableIndexOutsideSegment {
        /// Number of index values the predecessor path admits.
        count: u64,
    },
    /// The bytes that a byte-index load addresses past the end of the backing section.
    #[error("byte table of {count} entries lies past the section backing")]
    ByteMapBeyondBacking {
        /// Number of byte indices the guard admits.
        count: u64,
    },
    /// The largest byte of a byte table plus one differs from the entry count of the dispatch it feeds.
    #[error("byte table reaches {max_plus_one} entries, the dispatch table has {entries}")]
    ByteMapEntryMismatch {
        /// Largest byte value plus one, the number of entries the bytes address.
        max_plus_one: u64,
        /// Entry count of the dispatch table that the bytes index.
        entries: u64,
    },
    /// A table field overlaps an instruction that the walk reached.
    #[error("table field overlaps the instruction at {owner:?}")]
    TableEntryInsideInstruction {
        /// Section offset of the reached instruction that overlaps the table.
        owner: CoffSectionOffset,
    },
    /// Multiple original relocations write the same instruction bytes.
    #[error("relocations {first} and {second} overlap")]
    OverlappingRelocations {
        /// First original table ordinal.
        first: usize,
        /// Second original table ordinal.
        second: usize,
    },
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::{CoffFlowIssue, CoffTableUnresolved};

    #[test]
    fn an_unresolved_table_keeps_its_cause_as_the_immediate_source() {
        let issue = CoffFlowIssue::UnresolvedTable {
            cause: CoffTableUnresolved::NoFieldAtDestination,
        };

        let source = issue
            .source()
            .and_then(|source| source.downcast_ref::<CoffTableUnresolved>());
        assert_eq!(source, Some(&CoffTableUnresolved::NoFieldAtDestination));
    }
}
