use precision_coff::CoffSectionOffset;
use precision_coff_flow::CoffFlowEdgeKind;

use super::{CoffWitnessField, CoffWitnessSpot};

/// One relation of a walk that the witness lists beside the body, with the offsets it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoffWitnessRelation {
    /// A transfer into another root's stop offset, which the walk did not follow.
    CrossRootEntry {
        /// Section offset of the transferring instruction.
        from: CoffSectionOffset,
        /// Stop offset that another root's walk takes over.
        target: CoffSectionOffset,
        /// Kind of the transfer that reached the stop offset.
        kind: CoffFlowEdgeKind,
    },
    /// A same-section call relation, kept outside the rooted walk.
    Call {
        /// Section offset of the calling instruction.
        from: CoffSectionOffset,
        /// Section offset of the callee.
        target: CoffSectionOffset,
    },
    /// A declared root nested in this root's span, walked as a secondary entry of this root.
    NestedEntry {
        /// Section offset of the nested root's entry.
        entry: CoffSectionOffset,
    },
    /// One slot of a dispatch table that the walk evaluated, whether it was followed or not.
    TableSlot {
        /// Location of the dispatch jump that reads the table.
        dispatch: CoffWitnessSpot,
        /// The relocated table entry.
        slot: CoffWitnessField,
    },
    /// The displacement field of a dispatch jump, which names its table.
    DispatchDisplacement {
        /// Location of the dispatch jump.
        dispatch: CoffWitnessSpot,
        /// The relocated displacement field.
        field: CoffWitnessField,
    },
    /// The displacement field of a byte-index load, which names its byte table.
    ByteMapDisplacement {
        /// Location of the byte-index load.
        load: CoffWitnessSpot,
        /// The relocated displacement field.
        field: CoffWitnessField,
    },
}
