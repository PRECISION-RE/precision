use std::io;
use std::path::PathBuf;

use precision_claims::{ClaimId, ConflictId, ConflictIdParseError, Element, PolicyError};
use precision_project_format::{
    ConflictFileError, EntityFileError, EvidenceFileError, ManifestError, MergeRecordId,
    MergeRecordIdParseError, MergeReviewFileError, ProjectFile, RecordError,
};
use precision_store::{CommitError, StoreError};
use thiserror::Error;

use super::PreImageDivergence;
use crate::numbering::Sequence;
use crate::recovery::RecoveryConflict;

/// Failure of an operation on the journal.
#[derive(Debug, Error)]
pub enum JournalError {
    /// Canonical mutation was examined at another complete analysis view.
    #[error("canonical mutation analysis view changed")]
    AnalysisViewChanged(
        #[source] precision_error_cause::Cause<Box<super::AnalysisRevisionConflict>>,
    ),
    /// A family generation advance was made at another complete analysis view than the one it names.
    #[error("family generation advance analysis view changed")]
    FamilyGenerationViewChanged(
        #[source] precision_error_cause::Cause<Box<super::AnalysisRevisionConflict>>,
    ),
    /// Derived catalog integrity, qualification or admission failed.
    #[error("derived catalog operation refused")]
    Derived(#[from] crate::DerivedError),
    /// The opening outcomes could not retain their original reservation.
    #[error("catalogue opening outcomes could not retain their reservation")]
    OpeningOutcomeDetach(
        #[source] precision_resource_bounds::MemoryDetachError<crate::DerivedError>,
    ),
    /// The isolation cause backing does not have a representable allocation layout.
    #[error("isolation cause layout cannot be represented")]
    IsolationCauseLayout,
    /// The original isolation cause reservation could not be retained.
    #[error("isolation cause backing could not retain its reservation")]
    IsolationCauseDetach(
        #[source] precision_resource_bounds::MemoryDetachError<crate::DerivedError>,
    ),
    /// The original allocator could not create the charged isolation cause.
    #[error("isolation cause backing could not be allocated")]
    IsolationCauseAllocation(#[source] triomphe::AllocError),
    /// The pending isolation entry does not have a representable allocation layout.
    #[error("isolation history entry layout cannot be represented")]
    IsolationHistoryLayout,
    /// The isolation entry could not retain its original reservation.
    #[error("isolation history entry could not retain its reservation")]
    IsolationHistoryDetach(
        #[source] precision_resource_bounds::MemoryDetachError<crate::DerivedError>,
    ),
    /// The original allocator could not create the charged isolation history entry.
    #[error("isolation history entry could not be allocated")]
    IsolationHistoryAllocation(#[source] triomphe::AllocError),
    /// The temporary exact owner set could not be represented.
    #[error("isolation diagnostic workspace layout cannot be represented")]
    IsolationDiagnosticLayout,
    /// The original allocator could not create the temporary diagnostic owner set.
    #[error("isolation diagnostic workspace could not be allocated")]
    IsolationDiagnosticAllocation(#[source] std::collections::TryReserveError),
    /// The original diagnostic backing could not provide an exclusive registration.
    #[error("isolation diagnostic ownership could not be verified")]
    IsolationDiagnosticOwnership(#[source] precision_wire_model::SourceDiagnosticFinalizationError),
    /// Diagnostic traversal stopped without transferring its original refusal.
    #[error("isolation diagnostic traversal stopped without reporting its cause")]
    IsolationDiagnosticUnreported,
    /// The original admission could not authorize isolation retention before the effect.
    #[error("isolation diagnostic retention was refused")]
    IsolationDiagnosticRetention(
        #[source] precision_resource_bounds::DiagnosticRetentionError<crate::DerivedError>,
    ),
    /// The process cannot represent another unique journal instance.
    #[error("journal instance identity exhausted")]
    JournalInstanceIdentityExhausted,
    /// A candidate belongs to a different Journal.
    #[error("prepared isolation belongs to another journal")]
    IsolationJournalMismatch,
    /// The native input uses an unissued snapshot or a snapshot from another journal.
    #[error("native analysis snapshot does not belong to this journal")]
    NativeSnapshotMismatch,
    /// The accepted native analysis and its publication parts disagree.
    #[error("accepted native candidate differs at {field}")]
    NativeCandidateMismatch {
        /// Part of the candidate that differs.
        field: &'static str,
    },
    /// Checked arbitration failed while retaining the original source and account.
    #[error("scoped arbitration could not be prepared")]
    ScopedResolution(#[source] Box<precision_claims::ResolutionAdmissionError<JournalError>>),
    /// Admitted certificate observation storage could not be allocated.
    #[error("read certificate observation storage could not be allocated")]
    ReadCertificateAllocation(#[source] std::collections::TryReserveError),
    /// The admitted return-fact address storage could not be allocated.
    #[error("native return-fact address storage could not be allocated")]
    NativeReturnFactsAllocation(#[source] std::collections::TryReserveError),
    /// Complete retained or offered claim dependencies exceed configured resources.
    #[error("claim {claim} is not admitted")]
    ClaimAdmission {
        /// Exact claim whose complete dependencies were refused.
        claim: ClaimId,
        /// Original native claim and resource source chain.
        #[source]
        source: precision_error_cause::Cause<Box<precision_claims::ClaimError>>,
    },
    /// A retained record exceeds a configured resource bound.
    #[error("retained state exceeds its resource budget")]
    ResourceAdmission(#[from] precision_resource_bounds::ResourceBoundError),
    /// The schema marker is not UTF-8.
    #[error("the store schema marker is not UTF-8")]
    SchemaEncoding(#[source] std::str::Utf8Error),
    /// The schema marker is not a semantic version.
    #[error("the store schema marker is not a version")]
    SchemaVersion(#[source] semver::Error),
    /// A retained entity index key has no canonical element.
    #[error("a retained entity index key is malformed")]
    EntityKeyEncoding {
        /// Exact refused key.
        key: Vec<u8>,
    },
    /// A retained checkpoint key has no canonical sequence.
    #[error("a retained checkpoint key is malformed")]
    CheckpointKeyEncoding {
        /// Exact refused key.
        key: Vec<u8>,
    },
    /// A retained sequence key disagrees with its record.
    #[error("a retained {table} key disagrees with its record")]
    RetainedSequenceMismatch {
        /// Record domain.
        table: &'static str,
        /// Sequence encoded by the key.
        key: Sequence,
        /// Sequence declared by the record.
        recorded: Sequence,
    },
    /// A retained journal position is missing.
    #[error("retained journal sequence {expected} is missing before {actual}")]
    RetainedSequenceGap {
        /// Required next position in immutable history.
        expected: Sequence,
        /// Actual following position.
        actual: Sequence,
    },
    /// A retained watermark does not encode a sequence.
    #[error("a retained watermark has a malformed sequence")]
    WatermarkEncoding {
        /// Exact state key.
        key: Vec<u8>,
        /// Exact malformed value.
        value: Vec<u8>,
    },
    /// A retained watermark exceeds its admitted history.
    #[error("retained watermark {watermark} exceeds history through {through}")]
    WatermarkBeyondHistory {
        /// Exact state key.
        key: Vec<u8>,
        /// Refused watermark.
        watermark: Sequence,
        /// Last position allowed by the retained lifecycle.
        through: Sequence,
    },
    /// A checkpoint range is outside materialized immutable history.
    #[error("checkpoint {number} has an invalid retained range")]
    CheckpointRange {
        /// Exact ledger position.
        number: Sequence,
        /// Retained range.
        range: crate::JournalRange,
        /// Materialized journal endpoint.
        materialized: Sequence,
    },
    /// A checkpoint's commit presence contradicts its state.
    #[error("checkpoint {number} has inconsistent commit presence")]
    CheckpointCommitState {
        /// Exact ledger position.
        number: Sequence,
        /// Declared lifecycle state.
        state: crate::CheckpointState,
    },
    /// A journal entry key does not encode a sequence number.
    #[error("a journal sequence key is malformed")]
    SequenceKeyEncoding {
        /// Exact refused entry key.
        key: Vec<u8>,
    },
    /// Derived cache encoding, integrity or resource admission failed.
    #[error("the derived cache is refused")]
    Cache(#[from] crate::CacheError),
    /// An override cannot combine the claims of its target kind.
    #[error("the arbitration policy override is refused")]
    Policy(#[from] PolicyError),
    /// The store failed.
    #[error("the store failed")]
    Store(#[from] StoreError),
    /// A record could not be emitted in its canonical form.
    #[error("a record could not be emitted in its canonical form")]
    Emission(#[source] precision_project_format::EmissionError),
    /// A reserved record write was refused before it committed.
    #[error("a reserved record write was refused")]
    Reservation(#[source] precision_store::ReserveError<precision_project_format::EmissionError>),
    /// A commit failed: the entry may or may not be durable, and the journal refuses writes until the store is
    /// opened again and recovered.
    #[error(
        "a commit failed and its outcome is unknown: reopen the project to learn whether the entry became durable"
    )]
    CommitUncertain {
        /// Sequence number the entry would have had, when the failed commit appended an entry.
        sequence: Option<Sequence>,
        /// Why the commit failed.
        #[source]
        source: CommitError,
    },
    /// A record of the store cannot be read.
    #[error("a record of the {table} table cannot be read")]
    CorruptRecord {
        /// Name of the table.
        table: &'static str,
        /// Why the record is refused.
        #[source]
        source: RecordError,
    },
    /// The file of an entity cannot be built or written.
    #[error("an entity file is refused")]
    EntityFile(#[from] EntityFileError),
    /// The index holds the bytes of an entity file that does not parse.
    #[error("the index holds a corrupt file for {element:?}")]
    CorruptIndex {
        /// Element whose indexed file is corrupt.
        element: Element,
        /// Why the file is refused.
        #[source]
        source: precision_error_cause::Cause<Box<EntityFileError>>,
    },
    /// Expected conflict is absent from current arbitration.
    #[error("conflict {conflict} is absent from current arbitration")]
    UnknownConflict {
        /// Requested conflict identity.
        conflict: ConflictId,
    },
    /// Current evidence or policy differs from the reviewed snapshot.
    #[error("conflict {conflict} changed since its review")]
    ConflictReviewChanged {
        /// Requested conflict identity.
        conflict: ConflictId,
    },
    /// Qualified namespace evidence differs from the complete examined payload.
    #[error("conflict {conflict} examined analysis changed since its review")]
    ConflictReviewAnalysisChanged {
        /// Requested conflict identity.
        conflict: ConflictId,
        /// Caller-examined original evidence.
        expected: Option<Box<precision_claims::ExaminedAnalysis>>,
        /// Actual coherent writer evidence.
        actual: Option<Box<precision_claims::ExaminedAnalysis>>,
    },
    /// Current conflict refers to a participant missing from retained claims.
    #[error("conflict {conflict} refers to missing claim {claim}")]
    ConflictParticipantMissing {
        /// Current conflict identity.
        conflict: ConflictId,
        /// Missing original assertion.
        claim: ClaimId,
    },
    /// Current evidence cannot form a checked acknowledgement.
    #[error("current conflict evidence is inconsistent")]
    ConflictReviewEvidence(
        #[source] precision_error_cause::Cause<Box<precision_claims::ConflictAcknowledgementError>>,
    ),
    /// A recorded conflict resolution cannot be rebuilt to decide whether an offered one repeats it.
    #[error("recorded conflict resolution cannot be compared")]
    ResolutionComparison {
        /// Rebuild refusal of the recorded claim content.
        #[source]
        source: precision_error_cause::Cause<Box<precision_claims::ClaimError>>,
    },
    /// A review record exceeds the project record size; other conflicts are unaffected.
    #[error("the review of conflict {conflict} exceeds the project record size")]
    ConflictReviewRecordTooLarge {
        /// Conflict whose review record is refused.
        conflict: ConflictId,
        /// Refusal naming the bound, its limit and the attempted size.
        #[source]
        source: precision_resource_bounds::ResourceBoundError,
    },
    /// A decision claim exceeds the project record size; other claims are unaffected.
    #[error("the decision claim {claim} exceeds the project record size")]
    DecisionClaimTooLarge {
        /// Decision claim whose record is refused.
        claim: ClaimId,
        /// Refusal naming the bound, its limit and the attempted size.
        #[source]
        source: precision_resource_bounds::ResourceBoundError,
    },
    /// Canonical review file cannot be admitted or written.
    #[error("a conflict review file is refused")]
    ConflictFile(#[from] ConflictFileError),
    /// Indexed review content is corrupt.
    #[error("the index holds a corrupt review file for {conflict}")]
    CorruptConflictIndex {
        /// Conflict identified by the index key.
        conflict: ConflictId,
        /// Original canonical refusal.
        #[source]
        source: precision_error_cause::Cause<Box<ConflictFileError>>,
    },
    /// Review index key is not UTF-8.
    #[error("a conflict index key is not UTF-8")]
    ConflictKeyEncoding(#[source] std::str::Utf8Error),
    /// Review index key is not canonical conflict identity text.
    #[error("a conflict index key is not a canonical identifier")]
    ConflictKeyIdentity(#[source] ConflictIdParseError),
    /// Canonical immutable merge-review file cannot be admitted or written.
    #[error("an immutable merge-review file is refused")]
    MergeReviewFile(#[from] MergeReviewFileError),
    /// Evidence index key is not UTF-8.
    #[error("an evidence index key is not UTF-8")]
    EvidenceKeyEncoding(#[source] std::str::Utf8Error),
    /// Evidence index key is not a canonical address.
    #[error("an evidence index key is not a canonical address")]
    EvidenceKeyIdentity(#[source] precision_binary_model::InputIdentityParseError),
    /// A recorded pre-image disagrees with the preceding state of this path.
    #[error("entry {sequence} does not continue the recorded history of {file:?}")]
    HistoryImageMismatch {
        /// Entry whose pre-image differs.
        sequence: Sequence,
        /// Mutable project file.
        file: ProjectFile,
    },
    /// A current project file is missing, unrecorded or stale.
    #[error("the current index disagrees with the last journal image of {file:?}")]
    IndexImageMismatch {
        /// Mutable project file.
        file: ProjectFile,
    },
    /// An indexed file has no corresponding addition in the journal snapshot.
    #[error("the evidence index contains an unrecorded file at {address}")]
    UnrecordedEvidence {
        /// Address of the unexpected index row.
        address: precision_claims::EvidenceAddress,
    },
    /// The allocator refused storage for a checked index key or file.
    #[error("the admitted index bytes could not be allocated")]
    RetainedBytesAllocation(#[source] std::collections::TryReserveError),
    /// Evidence bytes are refused before they are stored.
    #[error("an evidence file is refused")]
    EvidenceFile(#[from] EvidenceFileError),
    /// An evidence address already holds other bytes; stored evidence is never replaced.
    #[error("the evidence file at address {address} already holds other bytes")]
    EvidenceBytesDiffer {
        /// Address the conflicting bytes were written under.
        address: precision_claims::EvidenceAddress,
    },
    /// Indexed immutable merge-review content is corrupt.
    #[error("the index holds a corrupt merge-review file for {record}")]
    CorruptMergeReviewIndex {
        /// Semantic merge record identified by the index key.
        record: MergeRecordId,
        /// Original canonical refusal.
        #[source]
        source: precision_error_cause::Cause<Box<MergeReviewFileError>>,
    },
    /// Immutable merge-review index key is not UTF-8.
    #[error("a merge-review index key is not UTF-8")]
    MergeReviewKeyEncoding(#[source] std::str::Utf8Error),
    /// Immutable merge-review index key is not a canonical semantic identity.
    #[error("a merge-review index key is not a canonical identifier")]
    MergeReviewKeyIdentity(#[source] MergeRecordIdParseError),
    /// The manifest cannot be written.
    #[error("the manifest is refused")]
    ManifestRefused(#[from] ManifestError),
    /// The index holds the bytes of a manifest that does not parse.
    #[error("the index holds a corrupt manifest")]
    CorruptManifestIndex {
        /// Why the manifest is refused.
        #[source]
        source: ManifestError,
    },
    /// An edit retracts a claim the file does not hold.
    #[error("the claim {claim} is not in the file of {element:?}")]
    UnknownClaim {
        /// Element whose file was edited.
        element: Element,
        /// The claim that is not there.
        claim: ClaimId,
    },
    /// The requested retraction belongs to another recorded owner.
    #[error("the claim {claim} of {element:?} belongs to another owner")]
    ClaimNotOwned {
        /// Element whose claim was requested.
        element: Element,
        /// Claim retained without modification.
        claim: ClaimId,
    },
    /// The journal holds no entry with that number.
    #[error("the journal holds no entry {sequence}")]
    NoSuchEntry {
        /// The number asked for.
        sequence: Sequence,
    },
    /// The entry is refused because a file it changes holds neither its pre-image nor its post-image; nothing is written.
    #[error(transparent)]
    PreImageDiverged(#[from] Box<PreImageDivergence>),
    /// The entry cannot be reverted because a file it changed has changed since.
    #[error(
        "entry {target} cannot be reverted: the file {file:?} is no longer as the entry left it"
    )]
    RevertConflict {
        /// Entry to revert.
        target: Sequence,
        /// File that differs from the entry's post-image.
        file: ProjectFile,
    },
    /// The entry of the command is recorded, and its files are not all written to the tree.
    #[error(
        "the command is recorded as entry {sequence} and is not yet written to the tree; do not give it again: an \
         open session writes it once what stops it is lifted, and without one the next command on the project \
         writes it first"
    )]
    Unwritten {
        /// The entry that stays pending.
        sequence: Sequence,
        /// Why its files could not be written.
        #[source]
        source: precision_error_cause::Cause<Box<JournalError>>,
    },
    /// The entry of the command is recorded and in the tree, and the store did not confirm that it is written.
    #[error(
        "the command is recorded as entry {sequence} and its files are written, but the store did not confirm it; \
         do not give it again"
    )]
    Unconfirmed {
        /// The entry that may still count as pending when the store is opened again.
        sequence: Sequence,
        /// Whether the store must be reopened before it is used again.
        reopen: bool,
        /// Why the store did not confirm it.
        #[source]
        source: precision_error_cause::Cause<Box<JournalError>>,
    },
    /// A file the entry changes cannot be replaced without losing what protects it, so nothing is recorded.
    #[error("this command is not recorded: the file {path} cannot be replaced")]
    Unreplaceable {
        /// The file.
        path: PathBuf,
        /// Why it cannot be replaced.
        #[source]
        source: io::Error,
    },
    /// A choice between two versions stopped after some of the files were written.
    #[error(
        "the choice stopped before every file was written; versions already set aside are kept as {}",
        listed(.kept)
    )]
    ChoiceStopped {
        /// Where the versions set aside before the stop are.
        kept: Vec<PathBuf>,
        /// Why the next file could not be written.
        #[source]
        source: precision_error_cause::Cause<Box<JournalError>>,
    },
    /// An earlier entry could not be written to the tree, so the command is not recorded.
    #[error(
        "this command is not recorded: the entry {sequence} is recorded before it and is not yet written to the \
         tree; it is written first, once what stops it is lifted"
    )]
    PendingEntry {
        /// First entry that is not in the tree.
        sequence: Sequence,
        /// Why its files could not be written.
        #[source]
        source: precision_error_cause::Cause<Box<JournalError>>,
    },
    /// An entry that is recorded still cannot be written, as a tick or a checkpoint finds it: neither records a
    /// command.
    #[error("the entry {sequence} is recorded and not yet written to the tree")]
    StillPending {
        /// First entry that is not in the tree.
        sequence: Sequence,
        /// Why its files could not be written.
        #[source]
        source: precision_error_cause::Cause<Box<JournalError>>,
    },
    /// A link stands where a file or a folder of the tree belongs.
    #[error("a file of the project is neither read nor written through a link")]
    Linked(#[source] precision_no_follow::LinkRefused),
    /// A file of the tree could not be written.
    #[error("the entry {sequence} could not be written to {path}")]
    Materialization {
        /// The entry that stays pending.
        sequence: Sequence,
        /// The file that could not be written.
        path: PathBuf,
        /// Why it could not be written.
        #[source]
        source: io::Error,
    },
    /// A file of the tree could not be read to check it.
    #[error("the file {path} could not be read")]
    TreeRead {
        /// The file.
        path: PathBuf,
        /// Why it could not be read.
        #[source]
        source: io::Error,
    },
    /// Physical canonical bytes could not be admitted or read before materialization.
    #[error("the physical project file {path} could not be read within its bounds{}", way_out(.source))]
    PhysicalFileRead {
        /// Canonical file whose current bytes remain unchanged.
        path: PathBuf,
        /// Configured admission or operating-system failure.
        #[source]
        source: precision_project_format::ReadError,
    },
    /// The temporary files a stopped run left in the tree could not be removed.
    #[error("the temporary files that a stopped run left under {path} could not be removed")]
    LeftoverRemoval {
        /// Directory that was cleaned.
        path: PathBuf,
        /// Failure of the listing or of a removal.
        #[source]
        source: io::Error,
    },
    /// A choice between the versions of a changed file is made by a person.
    #[error("a person chooses which version of a changed file is kept; show both versions to one")]
    DivergenceChoiceRequiresHuman,
    /// No recorded entry waits for a choice.
    #[error("no recorded entry waits for a choice between two versions")]
    NoDivergence,
    /// Leaving the project without a manifest would also remove the way back into it.
    #[error(
        "the project manifest is missing. Restore it or choose keep-recorded before continuing"
    )]
    MissingReviewedManifest,
    /// An entry, revision or file changed after the user inspected the versions.
    #[error("the pending change differs from the one reviewed, inspect both versions again")]
    DivergenceChanged,
    /// Replaying a pending entry would overwrite work it was not made on.
    #[error("recovery refuses to replay a pending entry")]
    Recovery(#[source] precision_error_cause::Cause<Box<RecoveryConflict>>),
    /// The store was written with a newer schema.
    #[error("the store schema {found} is newer than the supported schema {supported}")]
    SchemaTooNew {
        /// Version written in the store.
        found: String,
        /// Version this release reads.
        supported: String,
    },
    /// The store was written with an older schema and no upgrade step exists.
    #[error(
        "the store schema {found} is older than the supported schema {supported} and no upgrade step is available"
    )]
    SchemaUpgradeUnavailable {
        /// Version written in the store.
        found: String,
        /// Version this release reads.
        supported: String,
    },
    /// A store whose derived representation this build refuses: its bytes are unchanged.
    #[error("the store at schema {found} is refused unchanged: {refusal}")]
    StoreLayoutRefused {
        /// Schema version written in the store, `none` when the store has none.
        found: String,
        /// The typed cause of the refusal.
        refusal: crate::schema::StoreLayoutRefusal,
        /// Keeps the original charge for the returned diagnostic's variable-length names.
        diagnostic_memory:
            Option<triomphe::Arc<precision_resource_bounds::DetachedMemoryReservation>>,
    },
    /// The admitted layout diagnostic's custody could not be allocated.
    #[error("the store layout diagnostic custody allocation failed")]
    LayoutRefusalAllocation(#[source] triomphe::AllocError),
    /// The original account could not retain a variable-length layout diagnostic.
    #[error("the original memory account could not retain the store layout diagnostic")]
    LayoutRefusalDetach(
        #[source] precision_resource_bounds::MemoryDetachError<crate::DerivedError>,
    ),
    /// The stored layout control names an unknown representation or fails its integrity check: unchanged bytes.
    #[error("the stored layout control is refused unchanged: {source}")]
    LayoutControlRefused {
        /// The typed cause of the refusal.
        #[source]
        source: crate::schema::LayoutControlError,
    },
    /// The stored layout selector names an unknown version or fails its integrity check: unchanged bytes.
    #[error("the stored layout selector is refused unchanged: {source}")]
    LayoutSelectorRefused {
        /// The typed cause of the refusal.
        #[source]
        source: crate::schema::LayoutDirectoryError,
    },
    /// The stored family descriptor names an unknown version or fails its integrity check: unchanged bytes.
    #[error("the stored family descriptor is refused unchanged: {source}")]
    FamilyDescriptorRefused {
        /// The typed cause of the refusal.
        #[source]
        source: crate::schema::LayoutDirectoryError,
    },
    /// The layout selector names a generation that has no active family: nothing can be routed to it.
    #[error("the selected family generation {generation} has no active family")]
    SelectedFamilyNotActive {
        /// The generation the selector names.
        generation: u64,
    },
    /// The store layout lift discards derived state on the operator's decision: an LLM-origin request is refused.
    #[error("the store layout lift needs a human decision")]
    StoreLayoutLiftRequiresHuman,
    /// The store layout lift found nothing to lift: the store is admitted as it is.
    #[error("the store is admitted as it is; there is no refusal to lift ({admission:?})")]
    StoreLayoutNotRefused {
        /// The admission the store would take at open.
        admission: Box<crate::schema::StoreSchemaAdmission>,
    },
    /// A baseline loss record does not decode: its bytes are refused unchanged.
    #[error("a baseline loss record is refused unchanged: {source}")]
    BaselineLossRefused {
        /// The typed cause of the refusal.
        #[source]
        source: crate::schema::LayoutDirectoryError,
    },
    /// A namespace fence record does not decode: its bytes are refused unchanged.
    #[error("a namespace fence record is refused unchanged: {source}")]
    NamespaceFenceRefused {
        /// The typed cause of the refusal.
        #[source]
        source: crate::schema::LayoutDirectoryError,
    },
    /// A namespace route is missing for an existing namespace: a typed refusal, never a fallback generation.
    #[error("a namespace has no route to its generation; the operation is refused")]
    NamespaceRouteMissing,
    /// A namespace route does not decode: its bytes are refused unchanged.
    #[error("a namespace route is refused unchanged: {source}")]
    NamespaceRouteRefused {
        /// The typed cause of the refusal.
        #[source]
        source: crate::schema::LayoutDirectoryError,
    },
    /// A derived table name is not a valid table identity.
    #[error("a derived table identity is invalid: {0}")]
    TableIdentity(#[from] precision_store::TableNameError),
    /// A checkpoint is already in progress.
    #[error("the checkpoint {number} is still in progress")]
    CheckpointInProgress {
        /// The checkpoint in progress.
        number: Sequence,
    },
    /// No checkpoint with that number is waiting for its commit.
    #[error("no checkpoint {number} is waiting for its commit")]
    NoCheckpointPending {
        /// The number asked for.
        number: Sequence,
    },
    /// A durable entry has not reached the tree.
    #[error("the entry {sequence} is recorded and not yet written to the tree")]
    NotMaterialized {
        /// First entry that is not in the tree.
        sequence: Sequence,
    },
    /// The sequence numbers are exhausted.
    #[error("the sequence numbers are exhausted")]
    SequenceExhausted,
    /// A cut point interrupted the run.
    #[cfg(feature = "fault-injection")]
    #[error("a cut point interrupted the run")]
    Cut(#[from] precision_cut_points::CutInterrupt),
}

impl JournalError {
    /// Whether this is a refusal of the derived representation of a store, the kind the operator's store layout lift
    /// remedies.
    ///
    /// A schema newer than the build, an upgrade the build lacks, a retained canonical state that does not validate
    /// and a failing store are not: discarding derived state cannot repair them.
    #[must_use]
    pub const fn is_store_layout_refusal(&self) -> bool {
        self.store_layout_refusal_kind().is_some()
    }

    /// The same failure as a writer that records no command meets it: [`Self::PendingEntry`] told as
    /// [`Self::StillPending`].
    #[must_use]
    pub fn still_pending(self) -> Self {
        match self {
            Self::PendingEntry { sequence, source } => Self::StillPending { sequence, source },
            other => other,
        }
    }

    /// Whether the store this failure came from must be reopened before it is used again.
    ///
    /// True for a commit the engine failed, which may nevertheless be durable, and for the refusal of a write on a store
    /// that already had one. A commit that rolled back before the engine, such as an incomplete reservation, leaves the
    /// store usable.
    #[must_use]
    pub const fn requires_store_reopen(&self) -> bool {
        matches!(
            self,
            Self::CommitUncertain {
                source: CommitError::Backend(_),
                ..
            } | Self::Store(StoreError::ReopenRequired)
                | Self::Unconfirmed { reopen: true, .. }
        )
    }

    /// The stable name of the kind of store layout refusal this is, `None` for any other failure.
    ///
    /// The name is what a client matches on; the text of the refusal is its evidence.
    #[must_use]
    pub const fn store_layout_refusal_kind(&self) -> Option<&'static str> {
        match self {
            Self::StoreLayoutRefused { .. } => Some("store-layout"),
            Self::LayoutControlRefused { .. } => Some("layout-control"),
            Self::LayoutSelectorRefused { .. } => Some("layout-selector"),
            Self::FamilyDescriptorRefused { .. } => Some("family-descriptor"),
            Self::NamespaceRouteRefused { .. } => Some("namespace-route"),
            Self::NamespaceFenceRefused { .. } => Some("namespace-fence"),
            _ => None,
        }
    }
}

/// What a user does about a file of the tree that is above the bound on its size.
fn way_out(source: &precision_project_format::ReadError) -> String {
    use precision_resource_bounds::ResourceBoundError;

    match source {
        precision_project_format::ReadError::Bound(ResourceBoundError::LimitReached {
            bound,
            ..
        }) => format!("; move it elsewhere, or raise the bound {}", bound.name()),
        _ => String::new(),
    }
}

/// The paths of `kept`, one after the other.
fn listed(kept: &[PathBuf]) -> String {
    kept.iter()
        .map(|path| path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

impl From<super::AnalysisRevisionConflict> for JournalError {
    fn from(source: super::AnalysisRevisionConflict) -> Self {
        Self::AnalysisViewChanged(Box::new(source).into())
    }
}

impl From<RecoveryConflict> for JournalError {
    fn from(conflict: RecoveryConflict) -> Self {
        Self::Recovery(Box::new(conflict).into())
    }
}

impl From<precision_resource_bounds::ResourceRunError> for JournalError {
    fn from(cause: precision_resource_bounds::ResourceRunError) -> Self {
        Self::Derived(crate::DerivedError::from(cause))
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;
    use precision_claims::{ClaimError, ConflictAcknowledgementError, ConflictResolutionError};
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    fn assert_immediate<Cause: Error + 'static>(error: &JournalError, address: *const Cause) {
        let source = error.source().unwrap();
        assert_eq!(
            std::ptr::from_ref(source.downcast_ref::<Cause>().unwrap()),
            address
        );
        assert!(!source.is::<Box<Cause>>());
    }

    #[test]
    fn every_boxed_journal_source_retains_its_original_concrete_cause() {
        let claim = Box::new(ClaimError::from(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 1,
            attempted: 2,
        }));
        let address = std::ptr::from_ref(claim.as_ref());
        let failure = JournalError::ClaimAdmission {
            claim: ClaimId::from_digest([7; 32]),
            source: claim.into(),
        };
        assert_immediate(&failure, address);
        assert!(
            failure
                .source()
                .unwrap()
                .source()
                .unwrap()
                .is::<ResourceBoundError>()
        );

        let review = Box::new(ConflictAcknowledgementError::Resolution(
            ConflictResolutionError::EmptyClaims,
        ));
        let address = std::ptr::from_ref(review.as_ref());
        let failure = JournalError::ConflictReviewEvidence(review.into());
        assert_immediate(&failure, address);
        assert!(
            matches!(failure, JournalError::ConflictReviewEvidence(ref source)
            if matches!(source.as_ref(), ConflictAcknowledgementError::Resolution(
                ConflictResolutionError::EmptyClaims)))
        );

        let file = Box::new(ConflictFileError::OutOfOrder { line: 2 });
        let address = std::ptr::from_ref(file.as_ref());
        let failure = JournalError::CorruptConflictIndex {
            conflict: "0707070707070707070707070707070707070707070707070707070707070707"
                .parse()
                .unwrap(),
            source: file.into(),
        };
        assert_immediate(&failure, address);

        let file = Box::new(EntityFileError::BlankLine { line: 2 });
        let address = std::ptr::from_ref(file.as_ref());
        let element = Element::new(
            precision_binary_model::InputIdentity::of_content(b"image"),
            precision_binary_model::StageAddress::RuntimeImage(
                precision_binary_model::VirtualAddress::new(0),
            ),
        );
        let failure = JournalError::CorruptIndex {
            element,
            source: file.into(),
        };
        assert_immediate(&failure, address);

        let file = Box::new(MergeReviewFileError::OutOfOrder { line: 2 });
        let address = std::ptr::from_ref(file.as_ref());
        let failure = JournalError::CorruptMergeReviewIndex {
            record: "ab".repeat(32).parse().unwrap(),
            source: file.into(),
        };
        assert_immediate(&failure, address);

        let recovery = Box::new(RecoveryConflict::BaseMoved {
            sequence: Sequence::new(7),
            recorded: Some("branch-a".parse().unwrap()),
            current: Some("branch-b".parse().unwrap()),
        });
        let address = std::ptr::from_ref(recovery.as_ref());
        let failure = JournalError::Recovery(recovery.into());
        assert_immediate(&failure, address);
        let JournalError::Recovery(cause) = failure else {
            panic!("expected recovery")
        };
        let RecoveryConflict::BaseMoved {
            recorded, current, ..
        } = *cause.into_inner()
        else {
            panic!("expected moved base");
        };
        assert_eq!(recorded.unwrap().as_str(), "branch-a");
        assert_eq!(current.unwrap().as_str(), "branch-b");
    }

    #[test]
    fn concrete_recovery_conversion_keeps_the_immediate_recovery_error() {
        let failure = JournalError::from(RecoveryConflict::BaseMoved {
            sequence: Sequence::new(7),
            recorded: None,
            current: None,
        });
        assert!(failure.source().unwrap().is::<RecoveryConflict>());
        assert!(!failure.source().unwrap().is::<Box<RecoveryConflict>>());
    }

    #[test]
    fn only_a_failure_that_may_have_become_durable_requires_the_store_to_be_reopened() {
        let backend = JournalError::CommitUncertain {
            sequence: None,
            source: CommitError::new(precision_store::BackendError::new(std::io::Error::other(
                "gone",
            ))),
        };
        let rolled_back = JournalError::CommitUncertain {
            sequence: None,
            source: CommitError::IncompleteReservation,
        };

        assert!(backend.requires_store_reopen());
        assert!(JournalError::Store(StoreError::ReopenRequired).requires_store_reopen());
        assert!(!rolled_back.requires_store_reopen());
        assert!(!JournalError::Store(StoreError::Busy).requires_store_reopen());
    }
}
