//! Rooted source-section reachability hypotheses with original COFF backing.

#![forbid(unsafe_code)]

mod error;
mod graph;
mod tables;
mod traversal;

pub use error::{CoffFlowError, CoffFlowIssue};
pub use graph::{
    CoffByteMapBound, CoffCrossRootEntry, CoffFieldDestination, CoffFlowEdge, CoffFlowEdgeKind,
    CoffFlowExit, CoffFlowExitDestination, CoffFlowInstruction, CoffRelocatedField,
    CoffRootedByteMap, CoffRootedFlow, CoffRootedTable, CoffTableBound,
};
pub use tables::{
    CoffTableEndKind, CoffTableLayout, CoffTableSegment, CoffTableStartKind, CoffTableUnresolved,
};
pub use traversal::walk_coff_section;
