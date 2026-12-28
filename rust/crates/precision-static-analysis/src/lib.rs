//! Recursive x86 analysis with explicit seed evidence and unresolved transfers.
#![forbid(unsafe_code)]

mod admission;
mod constants;
mod graph;
mod qualification;
mod recovery;

pub use admission::{
    admit_retained_report, admit_retained_report_with_budget, charge_retained_report,
};
pub use constants::{
    ANALYZER_VERSION, DEFAULT_MINIMUM_STRING_CHARACTERS, RECURSIVE_ANALYSIS_PASS_NAME,
};
pub use graph::{
    AnalysisDiagnostic, AnalysisDiagnosticKind, BasicBlock, ControlFlowEdge, EdgeKind,
    FunctionCandidate, FunctionSearchCoverage, SeedEvidence, SeedOrigin, StaticAnalysis,
};
pub use graph::{CallGraph, CallGraphEdge};
pub use graph::{DataReference, StringCandidate, StringEncoding};
pub use graph::{IndexBound, JumpTable, JumpTableEntry};
pub use graph::{TransferDestination, TransferResolution};
pub use qualification::mapping_identity;
pub use qualification::{
    NativeQualification, NativeQualificationError, NativeQualificationRefusal, NativeReference,
    NativeReturnQuery, NoReturnFunctions, NoReturnOrderError, QualificationRequest,
};
pub use recovery::RecursiveAnalysis;
pub use recovery::{qualify_native, qualify_native_with_budget};
