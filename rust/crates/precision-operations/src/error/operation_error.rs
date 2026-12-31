use std::io;
use std::path::PathBuf;

use precision_binary_model::InputIdentity;
use precision_bounded_text::TextValueError;
use precision_claims::ClaimError;
use precision_disassembly::{SectionCodeError, SweepError, TokenError};
use precision_journal::{JournalError, Sequence};
use precision_loader::LoadError;
use precision_pass_host::PassFailure;
use precision_project::ProjectError;
use precision_project_format::EntityFileError;
use precision_resource_bounds::{ResourceBoundError, ResourceRunError};
use precision_version_control::VersionControlError;
use thiserror::Error;

/// Why an operation did not do what it was asked.
///
/// Each variant is a typed outcome the surfaces map to their own error codes: nothing here is a string to parse.
#[derive(Debug, Error)]
pub enum OperationError {
    /// A focused query has no report to answer from.
    #[error(transparent)]
    Query(#[from] crate::QueryError),
    /// The original request resource scope could not be constructed.
    #[error("original request resource scope failed")]
    RequestScope(#[from] precision_resource_bounds::RootResourceScopeError),
    /// Session invocation observation view or mutation failed.
    #[error("invocation session operation failed")]
    InvocationSession(#[from] crate::InvocationSessionError),
    /// A selection continuation was issued for another selected-analysis set.
    #[error("selected analysis listing continuation is stale")]
    SelectionStale {
        /// Digest the continuation was issued for.
        expected: crate::SelectionDigest,
        /// Digest of the current selected-analysis set.
        actual: crate::SelectionDigest,
    },
    /// The selected analyses could not be emitted in their identity form.
    #[error("selected analyses cannot be emitted in their identity form")]
    SelectionEmission(#[source] precision_project_format::EmissionError),
    /// Complete server-owned native producer preparation failed.
    #[error("native producer operation failed")]
    NativeProducer(#[from] crate::NativeProducerError),
    /// A loader associated its image with content other than the supplied bytes.
    #[error("loaded image identifies {found}, not actual content {expected}")]
    LoadedImageIdentity {
        /// Actual input byte identity.
        expected: InputIdentity,
        /// Identity returned by the loader.
        found: InputIdentity,
    },
    /// Conflict review actions require a human decision origin from the request context.
    #[error("reviewing a conflict requires a human decision")]
    ConflictRequiresHuman,
    /// Resolution choice does not select suitable examined participants.
    #[error("conflict resolution choice rejected: {0}")]
    ConflictResolutionChoice(#[from] super::ConflictResolutionChoiceError),
    /// Current complete evidence differs from the revision the caller examined.
    #[error("conflict {conflict} differs from its expected review revision")]
    ConflictRevisionChanged {
        /// Requested stable conflict identity.
        conflict: precision_claims::ConflictId,
        /// Evidence the caller examined.
        expected: precision_project_format::ConflictReviewRevision,
        /// Current evidence at the operation snapshot.
        found: precision_project_format::ConflictReviewRevision,
    },
    /// Complete conflict evidence cannot be canonically fingerprinted.
    #[error("conflict review evidence cannot be canonically encoded")]
    ConflictReviewRecord(#[from] precision_project_format::RecordError),
    /// Project arbitration policy changes require a human decision origin.
    #[error("changing the arbitration policy requires a human decision")]
    PolicyRequiresHuman,
    /// An address-only operation received an independent type entity.
    #[error("the operation requires a binary address, not {element:?}")]
    AddressRequired {
        /// Independent entity supplied.
        element: precision_claims::Element,
    },
    /// The input is not one the project has loaded.
    #[error("the input {input} is not loaded in this project")]
    InputNotLoaded {
        /// The identity asked for.
        input: InputIdentity,
    },
    /// The file an input was loaded from has other content now.
    #[error("the file {} holds {found} now, not the input {expected}", path.display())]
    InputFileChanged {
        /// The file.
        path: PathBuf,
        /// The identity the project recorded.
        expected: InputIdentity,
        /// The identity of the content now.
        found: InputIdentity,
    },
    /// The file of an input cannot be read.
    #[error("the input file {} cannot be read", path.display())]
    InputUnreadable {
        /// The file.
        path: PathBuf,
        /// What the file system reported.
        #[source]
        source: io::Error,
    },
    /// The path of an input is not text, so the project cannot remember it.
    #[error("the path {} is not text and cannot be remembered", path.display())]
    PathNotText {
        /// The path.
        path: PathBuf,
    },
    /// A file of the local state of the project cannot be read or written.
    #[error("the local state {} cannot be handled", path.display())]
    State {
        /// The file.
        path: PathBuf,
        /// What the file system reported.
        #[source]
        source: io::Error,
    },
    /// A file of the local state of the project is not one this program writes.
    #[error("the local state {} is malformed", path.display())]
    StateMalformed {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        #[source]
        source: serde_json::Error,
    },
    /// The element belongs to an input the project does not analyse.
    #[error("the input {input} is not analysed by this project")]
    InputNotAnalysed {
        /// The identity of the input.
        input: InputIdentity,
    },
    /// No change is left to undo.
    #[error("there is no change to undo")]
    NothingToUndo,
    /// No undone change is left to redo.
    #[error("there is no undone change to redo")]
    NothingToRedo,
    /// Changes are in effect and none of them is an edit of the caller.
    #[error("there is nothing to undo: no change in effect is recorded as this caller's")]
    NoOwnedEditToUndo,
    /// Changes are undone and none of them is an edit of the caller.
    #[error("there is nothing to redo: no undone change is recorded as this caller's")]
    NoOwnedUndoToRedo,
    /// An edit of the caller is in effect by a redo it may not reverse, and it has no other edit to undo.
    #[error(
        "there is nothing this caller may undo: the entry {revert}, the latest undo or redo of its entry {sequence}, \
         {author}; to reverse it, a human undoes the entry {sequence}"
    )]
    OwnEditNotUndoable {
        /// The edit of the caller.
        sequence: Sequence,
        /// The redo that stands on it.
        revert: Sequence,
        /// Who made that redo, as far as the journal says.
        author: super::RevertAuthor,
    },
    /// An edit of the caller is undone by an undo it may not reverse, and it has no other undo to redo.
    #[error(
        "there is nothing this caller may redo: the entry {revert}, the latest undo or redo of its entry {sequence}, \
         {author}; to reverse it, a human redoes the entry {sequence}"
    )]
    OwnUndoNotRedoable {
        /// The edit of the caller.
        sequence: Sequence,
        /// The undo that stands on it.
        revert: Sequence,
        /// Who made that undo, as far as the journal says.
        author: super::RevertAuthor,
    },
    /// The edit is not the caller's.
    #[error(
        "the entry {sequence} is not recorded as this caller's, and this caller undoes and redoes only its own"
    )]
    EntryNotOwned {
        /// The edit.
        sequence: Sequence,
    },
    /// The edit is the caller's and its latest undo or redo is not.
    #[error(
        "the entry {revert}, the latest undo or redo of the entry {sequence}, {author}: to reverse it, a human undoes \
         or redoes the entry {sequence}"
    )]
    RevertNotOwned {
        /// The edit of the caller.
        sequence: Sequence,
        /// The undo or redo that stands on it.
        revert: Sequence,
        /// Who made that undo or redo, as far as the journal says.
        author: super::RevertAuthor,
    },
    /// The caller loaded the input, and claims of others stand on it that the undo of the load would set aside.
    #[error(
        "the entry {sequence} loaded the input {input}, on which claims that are not recorded as this caller's stand \
         (count: {claims}): while they do, only a human undoes that load"
    )]
    InputInUse {
        /// The edit that loaded the input.
        sequence: Sequence,
        /// The input.
        input: InputIdentity,
        /// Claims of others that stand on it.
        claims: usize,
    },
    /// The entry is not an edit, so it cannot be undone.
    #[error("the entry {sequence} is not an edit and cannot be undone")]
    NotUndoable {
        /// The entry.
        sequence: Sequence,
    },
    /// The entry has been undone already.
    #[error("the entry {sequence} has been undone already")]
    AlreadyUndone {
        /// The entry.
        sequence: Sequence,
    },
    /// The entry was not undone, so there is nothing to redo.
    #[error("the entry {sequence} was not undone, so there is nothing to redo")]
    NotRedoable {
        /// The entry.
        sequence: Sequence,
    },
    /// A pass failed or was refused.
    #[error("{0}")]
    Pass(#[from] precision_error_cause::Cause<Box<PassFailure>>),
    /// The loader refused the input.
    #[error("the input is refused by the loader")]
    Load(#[from] LoadError),
    /// The image has no such section.
    #[error("{0}")]
    Section(#[from] SectionCodeError),
    /// The code cannot be swept.
    #[error("the code cannot be swept")]
    Sweep(#[from] SweepError),
    /// The tokens of the disassembly cannot be encoded.
    #[error("the tokens of the disassembly cannot be encoded")]
    Tokens(#[from] TokenError),
    /// A name or a comment is refused.
    #[error("the text is refused")]
    Text(#[from] TextValueError),
    /// A claim is refused.
    #[error("the claim is refused")]
    Claim(#[from] precision_error_cause::Cause<Box<ClaimError>>),
    /// An entity file of the journal is refused.
    #[error("an entity file of the journal is refused")]
    EntityFile(#[from] EntityFileError),
    /// A resource bound was reached.
    #[error("{0}")]
    Bound(#[from] ResourceBoundError),
    /// Checked resource execution refused its declarations or completion.
    #[error("resource admission failed: {0}")]
    ResourceAdmission(#[source] ResourceRunError),
    /// The project failed.
    #[error("the project failed")]
    Project(#[from] precision_error_cause::Cause<Box<ProjectError>>),
    /// The journal failed.
    #[error("the journal failed")]
    Journal(#[from] precision_error_cause::Cause<Box<JournalError>>),
    /// Version control failed.
    #[error("version control failed")]
    VersionControl(#[from] VersionControlError),
}

impl From<ResourceRunError> for OperationError {
    fn from(cause: ResourceRunError) -> Self {
        match cause {
            ResourceRunError::Resource(source) => Self::Bound(source),
            other => Self::ResourceAdmission(other),
        }
    }
}

impl From<PassFailure> for OperationError {
    fn from(failure: PassFailure) -> Self {
        Self::Pass(Box::new(failure).into())
    }
}

impl From<Box<PassFailure>> for OperationError {
    fn from(failure: Box<PassFailure>) -> Self {
        Self::Pass(failure.into())
    }
}

impl From<Box<ClaimError>> for OperationError {
    fn from(cause: Box<ClaimError>) -> Self {
        Self::Claim(cause.into())
    }
}

impl From<Box<ProjectError>> for OperationError {
    fn from(cause: Box<ProjectError>) -> Self {
        Self::Project(cause.into())
    }
}

impl From<Box<JournalError>> for OperationError {
    fn from(cause: Box<JournalError>) -> Self {
        Self::Journal(cause.into())
    }
}

impl From<ClaimError> for OperationError {
    fn from(cause: ClaimError) -> Self {
        Self::Claim(Box::new(cause).into())
    }
}

impl From<ProjectError> for OperationError {
    fn from(cause: ProjectError) -> Self {
        Self::Project(Box::new(cause).into())
    }
}

impl From<JournalError> for OperationError {
    fn from(cause: JournalError) -> Self {
        Self::Journal(Box::new(cause).into())
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    use super::{ClaimError, JournalError, OperationError, ProjectError};

    #[test]
    fn checked_admission_retains_the_original_numeric_or_declaration_cause() {
        use precision_resource_bounds::ResourceRunError;
        let numeric = ResourceBoundError::LimitReached {
            bound: ResourceBound::InputSize,
            limit: 257,
            attempted: 258,
        };
        let failure = OperationError::from(ResourceRunError::Resource(numeric));
        assert!(matches!(failure, OperationError::Bound(found) if found == numeric));
        assert_eq!(
            failure
                .source()
                .unwrap()
                .downcast_ref::<ResourceBoundError>(),
            Some(&numeric)
        );
        assert_eq!(failure.to_string(), numeric.to_string());
        let undeclared = ResourceRunError::Undeclared {
            bound: ResourceBound::InputSize,
        };
        let failure = OperationError::from(undeclared);
        assert_eq!(
            failure.source().unwrap().downcast_ref::<ResourceRunError>(),
            Some(&undeclared)
        );
    }

    #[test]
    fn concrete_and_existing_boxed_pass_failures_keep_the_hosted_cause() {
        use precision_pass_host::{
            MemoryInFlightRecord, Pass, PassContext, PassFailure, PassHost, PassIdentity,
            PassSelection, PassStop, PassTrigger,
        };

        struct RefusedPass(PassIdentity);

        impl Pass for RefusedPass {
            type Output = ();

            fn identity(&self) -> &PassIdentity {
                &self.0
            }

            fn run(&self, _: &PassContext) -> Result<std::ops::ControlFlow<()>, PassStop> {
                Err(PassStop::DeadlineReached)
            }
        }

        let pass = RefusedPass(PassIdentity::built_in("source-test").unwrap());
        let host = PassHost::builder()
            .bounds(precision_resource_bounds::ResourceBounds::default())
            .selection(PassSelection::normal())
            .record(std::sync::Arc::new(MemoryInFlightRecord::new()))
            .build();
        let concrete = OperationError::from(host.run(&pass, PassTrigger::Requested).unwrap_err());
        assert!(concrete.source().unwrap().is::<PassFailure>());
        assert!(!concrete.source().unwrap().is::<Box<PassFailure>>());
        let boxed = Box::new(host.run(&pass, PassTrigger::Requested).unwrap_err());
        let address = std::ptr::from_ref(boxed.as_ref());
        let failure = OperationError::from(boxed);
        assert_eq!(
            std::ptr::from_ref(
                failure
                    .source()
                    .unwrap()
                    .downcast_ref::<PassFailure>()
                    .unwrap()
            ),
            address
        );
        let OperationError::Pass(cause) = failure else {
            panic!("expected pass")
        };
        assert_eq!(std::ptr::from_ref(cause.into_inner().as_ref()), address);
    }

    #[test]
    fn public_error_owners_keep_send_and_sync_capabilities() {
        fn requires_send_sync<T: Send + Sync>() {}
        requires_send_sync::<OperationError>();
        requires_send_sync::<ProjectError>();
        requires_send_sync::<JournalError>();
        requires_send_sync::<precision_pass_host::RecordError>();
        requires_send_sync::<precision_project::RejectedNote>();
        requires_send_sync::<precision_project_format::EntityFileError>();
        requires_send_sync::<precision_project_format::ConflictFileError>();
    }

    #[test]
    fn existing_box_routes_preserve_each_allocation_and_immediate_cause() {
        let claim = Box::new(ClaimError::from(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 1,
            attempted: 2,
        }));
        let address = std::ptr::from_ref(claim.as_ref());
        let failure = OperationError::from(claim);
        assert_eq!(
            std::ptr::from_ref(
                failure
                    .source()
                    .unwrap()
                    .downcast_ref::<ClaimError>()
                    .unwrap()
            ),
            address
        );
        assert!(!failure.source().unwrap().is::<Box<ClaimError>>());
        let OperationError::Claim(cause) = failure else {
            panic!("expected claim")
        };
        assert_eq!(std::ptr::from_ref(cause.into_inner().as_ref()), address);

        let project = Box::new(ProjectError::NotAProject {
            path: "missing".into(),
        });
        let address = std::ptr::from_ref(project.as_ref());
        let failure = OperationError::from(project);
        assert_eq!(
            std::ptr::from_ref(
                failure
                    .source()
                    .unwrap()
                    .downcast_ref::<ProjectError>()
                    .unwrap()
            ),
            address
        );
        assert!(!failure.source().unwrap().is::<Box<ProjectError>>());
        let OperationError::Project(cause) = failure else {
            panic!("expected project")
        };
        assert_eq!(std::ptr::from_ref(cause.into_inner().as_ref()), address);

        let journal = Box::new(JournalError::NoSuchEntry {
            sequence: precision_journal::Sequence::new(7),
        });
        let address = std::ptr::from_ref(journal.as_ref());
        let failure = OperationError::from(journal);
        assert_eq!(
            std::ptr::from_ref(
                failure
                    .source()
                    .unwrap()
                    .downcast_ref::<JournalError>()
                    .unwrap()
            ),
            address
        );
        assert!(!failure.source().unwrap().is::<Box<JournalError>>());
        let OperationError::Journal(cause) = failure else {
            panic!("expected journal")
        };
        assert_eq!(std::ptr::from_ref(cause.into_inner().as_ref()), address);
    }

    #[test]
    fn public_claim_refusal_preserves_immediate_and_configured_resource_causes() {
        let bound = ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 257,
            attempted: 300,
        };
        let failure = OperationError::from(ClaimError::from(bound));
        let claim = failure
            .source()
            .unwrap()
            .downcast_ref::<ClaimError>()
            .unwrap();
        assert!(matches!(
            claim,
            ClaimError::TooManyDependencies {
                count: 300,
                max: 257,
                ..
            }
        ));
        assert_eq!(
            claim.source().unwrap().downcast_ref::<ResourceBoundError>(),
            Some(&bound)
        );
    }

    #[test]
    fn public_project_and_journal_refusals_preserve_each_immediate_cause() {
        let failure = OperationError::from(ProjectError::Journal(JournalError::NoSuchEntry {
            sequence: precision_journal::Sequence::new(7),
        }));
        let project = failure
            .source()
            .unwrap()
            .downcast_ref::<ProjectError>()
            .unwrap();
        let journal = project
            .source()
            .unwrap()
            .downcast_ref::<JournalError>()
            .unwrap();
        assert!(
            matches!(journal, JournalError::NoSuchEntry { sequence } if *sequence == precision_journal::Sequence::new(7))
        );

        let failure = OperationError::from(JournalError::NoSuchEntry {
            sequence: precision_journal::Sequence::new(9),
        });
        let journal = failure
            .source()
            .unwrap()
            .downcast_ref::<JournalError>()
            .unwrap();
        assert!(
            matches!(journal, JournalError::NoSuchEntry { sequence } if *sequence == precision_journal::Sequence::new(9))
        );
    }
}
