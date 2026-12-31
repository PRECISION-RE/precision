//! The domain implementation of every operation of the registry.
//!
//! Input loading, disassembly and static analysis share one project with attributed decisions, claims and policies.
//! History, checkpoints and fact/conflict queries expose the retained project state.
//! Synchronous domain calls carry no wire types; surfaces map their requests and results at the boundary.
//!
//! Every operation pass runs through the pass host.
//! Project-local in-flight identities survive a process crash and disable interrupted passes on restart.
//! Safe mode admits only requested built-in passes.

#![forbid(unsafe_code)]

mod cache;
mod config;
pub mod constants;
mod decisions;
mod error;
mod execution;
mod file_in_flight_error;
mod file_in_flight_record;
mod identity;
mod input_locations;
mod input_reading;
mod loaded_body;
mod loaded_input;
mod native;
mod query;
mod record;
mod requests;
mod results;

pub use cache::{ProviderRole, StaticAnalysisResult, StaticCacheError, StaticCacheOutcome};
pub use config::{AnalysisParts, OperationsConfig};
pub use error::{ConflictResolutionChoiceError, OperationError, RevertAuthor};
pub use execution::{
    InvocationBinding, InvocationSessionError, Operations, RequestScope, SelectionDigest,
};
pub use file_in_flight_record::FileInFlightRecord;
pub use identity::NativeIdentityError;
pub use input_reading::InputReadError;
pub use loaded_body::{LoadedBodyContent, LoadedBodyContentError, LoadedBodyContentInput};
pub use loaded_input::LoadedInput;
pub use native::{
    ANALYSIS_SEMANTICS_VERSION, InvocationObservation, InvocationState, NativeCachePreparation,
    NativeProducerError, PreparedNativeAnalysis, ProjectedRecomputeBatch, ProviderAttestationError,
    QualifiedAnalysisResult, RecomputeFailure, RecomputeProgress, RecomputeResult,
};
use precision_journal::ReadSelectors;
pub use precision_journal::{StoredReport, StoredReportIdentity};
pub use query::{
    AddressComment, AddressPlacement, CodeBlock, CodeError, CodeFunction, CodeLine, CodeListing,
    CodeName, CodeReference, CodeSource, CodeString, ContainingFunctions, FunctionName,
    FunctionNameRole, FunctionReturn, FunctionRow, FunctionSearch, HoldingFunction,
    InstructionStanding, PatternError, QueryError, QueryReport, QueryView, ReferenceEnd,
    ReferenceKey, ReferenceKind, ReferencePage, ReferenceRow, References, RelationSupport,
    ReportLookup, ReportParameters, RowSupport, StringMatch, StringSearch, TextFilter, TextPattern,
    TimedActivity,
};
pub use requests::ConflictResolutionChoice;
pub use results::{
    Annotations, ChangeReceipt, DecoderComparisonResult, LinearDisassemblyResult, ProjectStatus,
};

pub use results::{
    ConflictAttention, ConflictDetails, ConflictReviewState, CurrentConflict, ReviewedConflict,
};
