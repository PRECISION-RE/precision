//! The journal of attributed changes.
//!
//! Every change of the project state is an entry appended to the store before any file of the canonical tree
//! changes. The entry binds the revision it was made on and the complete content of each touched file before and
//! after, each file naming its input, with the attribution at the recorded tracking level. The files are then materialized from the
//! entry by temporary file, flush and rename, and recovery replays what a crash left pending or refuses with a
//! typed conflict. Undo appends the inverse entry. The journal also keeps the checkpoint ledger the
//! version-control layer follows, and the change events keyed by sequence number.
//!
//! The store schema version is the constant in [`constants`].

#![forbid(unsafe_code)]

#[macro_use]
mod macros;

mod cache;
mod checkpoint;
pub mod constants;
mod derived;
mod digest;
mod evidence_page;
mod evidence_position;

mod entry;
mod error;
mod events;
mod numbering;
mod outcome;
mod recovery;
mod request;
mod revision;
mod schema;
mod service;
mod tables;

pub use cache::{CacheConfiguration, CacheError, CacheIdentity, CacheKey, CacheWriteOutcome};
pub use checkpoint::{CheckpointPlan, CheckpointRecord, CheckpointState, JournalRange};
pub use derived::{
    AnalysisRevision, CatalogFigure, CatalogNamespace, CatalogRefusal, CatalogUsage,
    DerivedAttestationError, DerivedCatalog, DerivedError, DerivedNamespace, DerivedOutputError,
    DerivedRecipe, DiscardedBaselines, FamilyFault, FamilyFaultSite, FamilyIsolation,
    GenerationAdvance, IsolationCause, IsolationReport, NamespaceFencing, NamespaceMetadataSource,
    NamespaceSource, NamespaceState, NamespaceUnverified, PayloadPageRequest, PendingCause,
    ProducerCapability, PublicationOutcome, PublicationResources, RecipeSource, RetentionHold,
    RetentionLimit, StoredAttestationSyntax, StoredClaimIdentityFailure, StoredClaimShapeFailure,
    StoredControlSyntax, StoredModelRefusal, StoredRowCause, UnverifiedFigure, UnverifiedOperation,
};
pub use digest::ContentDigest;
pub use entry::{
    ConflictChange, EntityChange, EvidenceChange, JournalEntry, ManifestChange, MergeReviewChange,
    OperationKind,
};
pub use error::{AnalysisRevisionConflict, JournalError, PreImageDivergence};
pub use events::ChangeEvent;
pub use evidence_page::EvidencePage;
pub use evidence_position::EvidencePosition;
pub use numbering::Sequence;
pub use outcome::AppendOutcome;
pub use recovery::{
    DivergedFile, DivergenceChoice, PendingDivergence, RecoveryConflict, RecoveryReport,
};
pub use request::{
    AppendRequest, ClaimEdit, ConflictReviewRequest, EntityEdit, ManifestEdit, RecoveryConfirmation,
};
pub use revision::{RevisionKind, RevisionName};
pub use schema::{
    DerivedDiscard, FamilyGeneration, LayoutControlError, LayoutDirectoryError, StoreLayoutLift,
    StoreLayoutRefusal, StoreSchemaAdmission, StoreSchemaVersion,
};
pub use service::{
    AdmittedReadCertificate, AnalysisSummary, ArbitrationSnapshot, ConflictFileRefusal,
    ConflictSnapshot, EvidenceKind, Journal, ListingPage, NamespaceEvidence, NamespaceEvidenceRef,
    NamespaceMetadataPage, NamespaceMetadataPageRequest, NamespaceSummary, OpeningCheckpoint,
    PreparedFamilyIsolation, SelectionHeaders,
};

pub use service::CurrentConflictEvidence;
pub use service::{
    ANALYSIS_SEMANTICS_VERSION, AcceptedNativeAnalysis, NativeAnalysisPublication,
    NativeCachePreparation, NativeExecutionRequest, NativeIdentityError, NativePreparationError,
    NativeProviders, NativeRunError, PreparedAnalysis, ProviderAttestationError, ProviderRole,
    ReadSelectors, StaticCacheError, StaticCacheOutcome, StoredReport, StoredReportIdentity,
    StoredReportRead, StoredReportRequest, native_producer_declarations,
    native_retention_declarations,
};

#[cfg(feature = "test-support")]
pub use service::AnalysisStatusSnapshot;

#[cfg(feature = "test-support")]
pub mod stack_probe;

#[cfg(feature = "test-support")]
pub mod item_materialization_probe;
