use std::error::Error;
use std::io;

use connectrpc::{ConnectError, ErrorCode};
use precision_journal::JournalError;
use precision_operations::OperationError;
use precision_operations::constants::LOAD_PASS_NAME;
use precision_pass_host::{PassFailure, PassFailureKind, PassStop};
use precision_project::ProjectError;
use precision_project_format::FileChangeRefusal;

use super::constants::{
    DIVERGENCE_REMEDY, ENTRY_NOT_OWNED_REMEDY, FILE_DENIED_REMEDY, HELD_OPEN_REMEDY,
    INPUT_IN_USE_REMEDY, INTERNAL_ERROR_MESSAGE, NO_FUNCTION_REMEDY, NOT_MATERIALIZED_REMEDY,
    NOTHING_OWNED_REMEDY, PENDING_ENTRY_REMEDY, READ_ONLY_REMEDY, REOPEN_REMEDY,
    REPORT_DAMAGED_REMEDY, REPORT_MISSING_REMEDY, REVERT_CONFLICT_REMEDY, REVERT_NOT_OWNED_REMEDY,
    RIGHTS_NOT_CARRIED_REMEDY, UNCONFIRMED_REMEDY, UNWRITTEN_REMEDY,
};
use super::error_diagnostic::ErrorDiagnostic;
use super::received_refusal;
use super::refusal_detail::{with_remedies, with_remedy};

/// The Connect error code of each typed outcome of the operations.
///
/// Exhaustive operation mapping requires a code for every typed outcome.
#[derive(Debug, Clone, Copy)]
pub struct ErrorCodes;

impl ErrorCodes {
    /// Maximum token length of the canonical Connect error-code vocabulary.
    pub(crate) fn maximum_code_bytes() -> u64 {
        ErrorCode::FailedPrecondition.as_str().len() as u64
    }

    /// Maps an operation failure, retaining its typed cause locally.
    ///
    /// Internal failures are logged in full and carry a generic public message.
    #[must_use]
    pub fn of(error: OperationError) -> ConnectError {
        let code = Self::code(&error);
        let remedy = match &error {
            OperationError::Query(precision_operations::QueryError::ReportMissing { .. }) => {
                Some(REPORT_MISSING_REMEDY)
            }
            OperationError::Query(precision_operations::QueryError::NoFunction { .. }) => {
                Some(NO_FUNCTION_REMEDY)
            }
            OperationError::EntryNotOwned { .. } => Some(ENTRY_NOT_OWNED_REMEDY),
            OperationError::RevertNotOwned { .. }
            | OperationError::OwnEditNotUndoable { .. }
            | OperationError::OwnUndoNotRedoable { .. } => Some(REVERT_NOT_OWNED_REMEDY),
            OperationError::InputInUse { .. } => Some(INPUT_IN_USE_REMEDY),
            OperationError::NoOwnedEditToUndo | OperationError::NoOwnedUndoToRedo => {
                Some(NOTHING_OWNED_REMEDY)
            }
            _ if Self::damaged_report(&error).is_some() => Some(REPORT_DAMAGED_REMEDY),
            _ if matches!(
                code,
                ErrorCode::FailedPrecondition | ErrorCode::Aborted | ErrorCode::Unknown
            ) =>
            {
                Self::journal_remedy(&error)
            }
            _ => None,
        };
        let remedies: Vec<&'static str> = [
            received_refusal::of(&error).map(|(_, step)| step),
            remedy,
            Self::divergence_remedy(&error),
            Self::file_remedy(&error),
        ]
        .into_iter()
        .flatten()
        .collect();
        let refusal = ConnectError::new(code, Self::public_message(&error)).with_source(error);
        match remedies.as_slice() {
            [] => refusal,
            &[action] => with_remedy(refusal, action),
            actions => with_remedies(refusal, actions),
        }
    }

    /// Public operation diagnostic with full private logging for internal failures.
    pub(crate) fn public_message(error: &OperationError) -> String {
        Self::public_diagnostic(error).to_string()
    }

    /// Public diagnostic stream with full private logging for internal failures.
    pub(crate) fn public_diagnostic(error: &OperationError) -> ErrorDiagnostic<'_> {
        // A store that must be reopened is told to the caller, and stays in the local log with its whole cause.
        if Self::code(error) == ErrorCode::Internal
            || Self::journal_errors(error).any(JournalError::requires_store_reopen)
        {
            tracing::error!(
                cause = %ErrorDiagnostic::Chain(error),
                error = ?error,
                "API request failed internally"
            );
        }
        Self::diagnostic(error)
    }

    /// Exact public diagnostic stream without copying the message or logging private causes.
    pub(crate) fn diagnostic(error: &OperationError) -> ErrorDiagnostic<'_> {
        if let Some(report) = Self::damaged_report(error) {
            ErrorDiagnostic::StoredReport(report)
        } else if Self::code(error) == ErrorCode::Internal {
            ErrorDiagnostic::GenericInternal
        } else {
            ErrorDiagnostic::Chain(error)
        }
    }

    /// Logs an internal failure and retains its typed cause outside the wire message.
    pub(crate) fn internal(error: impl Error + Send + Sync + 'static) -> ConnectError {
        tracing::error!(
            cause = %ErrorDiagnostic::Chain(&error),
            error = ?error,
            "API request failed internally"
        );
        ConnectError::new(ErrorCode::Internal, INTERNAL_ERROR_MESSAGE).with_source(error)
    }

    /// The Connect code of an operation error.
    #[must_use]
    pub fn code(error: &OperationError) -> ErrorCode {
        if let Some((code, _)) = received_refusal::of(error) {
            return code;
        }
        if Self::file_remedy(error).is_some() || Self::damaged_report(error).is_some() {
            return ErrorCode::FailedPrecondition;
        }
        match error {
            OperationError::RequestScope(source) => match source {
                precision_resource_bounds::RootResourceScopeError::Resource(cause) => {
                    Self::resource_run_code(cause)
                }
                precision_resource_bounds::RootResourceScopeError::LayoutOverflow
                | precision_resource_bounds::RootResourceScopeError::FrameReleaseExceedsReservation { .. }
                | precision_resource_bounds::RootResourceScopeError::Allocation(_) => ErrorCode::Internal,
            },
            OperationError::InvocationSession(cause) => match cause {
                precision_operations::InvocationSessionError::Stale { .. } => ErrorCode::Aborted,
                precision_operations::InvocationSessionError::RevisionOverflow { .. } => {
                    ErrorCode::ResourceExhausted
                }
                precision_operations::InvocationSessionError::Entropy(_) => ErrorCode::Internal,
            },
            OperationError::NativeProducer(source) => Self::native_code(source),
            OperationError::Query(source) => match source {
                precision_operations::QueryError::ReportMissing { .. }
                | precision_operations::QueryError::ReportUnavailable(_) => {
                    ErrorCode::FailedPrecondition
                }
                precision_operations::QueryError::HeldWithoutReport => ErrorCode::Internal,
                precision_operations::QueryError::OffsetUnmapped { .. } => {
                    ErrorCode::InvalidArgument
                }
                precision_operations::QueryError::AddressOutsideImage { .. }
                | precision_operations::QueryError::AddressWithoutFileBytes { .. }
                | precision_operations::QueryError::NoFunction { .. }
                | precision_operations::QueryError::FunctionWithoutFileBytes { .. }
                | precision_operations::QueryError::RangeWithoutFileBytes { .. } => {
                    ErrorCode::NotFound
                }
                precision_operations::QueryError::TimeBudget { .. } => ErrorCode::DeadlineExceeded,
                precision_operations::QueryError::Pattern(refused) => match refused {
                    precision_operations::PatternError::Syntax(_)
                    | precision_operations::PatternError::Build(_)
                    | precision_operations::PatternError::Simulation(_) => ErrorCode::InvalidArgument,
                    precision_operations::PatternError::TooDeep { .. }
                    | precision_operations::PatternError::TooLarge { .. } => {
                        ErrorCode::ResourceExhausted
                    }
                },
            },
            OperationError::ResourceAdmission(source) => Self::resource_run_code(source),
            OperationError::PolicyRequiresHuman
            | OperationError::ConflictRequiresHuman
            | OperationError::EntryNotOwned { .. }
            | OperationError::RevertNotOwned { .. } => ErrorCode::PermissionDenied,
            OperationError::ConflictRevisionChanged { .. }
            | OperationError::SelectionStale { .. } => ErrorCode::Aborted,
            OperationError::InputNotLoaded { .. } | OperationError::Section(_) => {
                ErrorCode::NotFound
            }
            OperationError::InputFileChanged { .. }
            | OperationError::InputNotAnalysed { .. }
            | OperationError::NothingToUndo
            | OperationError::NothingToRedo
            | OperationError::NoOwnedEditToUndo
            | OperationError::NoOwnedUndoToRedo
            | OperationError::OwnEditNotUndoable { .. }
            | OperationError::OwnUndoNotRedoable { .. }
            | OperationError::InputInUse { .. }
            | OperationError::NotUndoable { .. }
            | OperationError::AlreadyUndone { .. }
            | OperationError::NotRedoable { .. } => ErrorCode::FailedPrecondition,
            OperationError::InputUnreadable { source, .. } => Self::input_io_code(source),
            OperationError::AddressRequired { .. }
            | OperationError::LoadedImageIdentity { .. }
            | OperationError::PathNotText { .. }
            | OperationError::Load(_)
            | OperationError::Sweep(_)
            | OperationError::Text(_)
            | OperationError::Claim(_)
            | OperationError::ConflictResolutionChoice(_) => ErrorCode::InvalidArgument,
            OperationError::Bound(_)
            | OperationError::EntityFile(precision_project_format::EntityFileError::Bound(_)) => {
                ErrorCode::ResourceExhausted
            }
            OperationError::Pass(failure) => Self::pass_code(failure),
            OperationError::Journal(journal) => Self::journal_code(journal),
            OperationError::Project(project) => match project.as_ref() {
                ProjectError::Journal(journal) => Self::journal_code(journal),
                _ => ErrorCode::Internal,
            },
            OperationError::State { .. }
            | OperationError::StateMalformed { .. }
            | OperationError::Tokens(_)
            | OperationError::EntityFile(_)
            | OperationError::VersionControl(_)
            | OperationError::ConflictReviewRecord(_)
            | OperationError::SelectionEmission(_) => ErrorCode::Internal,
        }
    }

    /// A read of an existing result failed. A producer error while encoding a new one has no repair target.
    fn damaged_report(error: &OperationError) -> Option<&(dyn Error + 'static)> {
        let start: &(dyn Error + 'static) = error;
        std::iter::successors(Some(start), |&cause| cause.source()).find(|cause| {
            matches!(
                cause.downcast_ref::<precision_operations::StaticCacheError>(),
                Some(precision_operations::StaticCacheError::StoredPayload { .. })
            ) || matches!(
                cause.downcast_ref::<precision_journal::CacheError>(),
                Some(
                    precision_journal::CacheError::ContentMismatch { .. }
                        | precision_journal::CacheError::DamagedStamp { .. }
                )
            )
        })
    }

    /// Give the outcome of the outer command before advice about the file that stopped it.
    fn journal_remedy(error: &(dyn Error + 'static)) -> Option<&'static str> {
        Self::journal_errors(error).find_map(|journal| match journal {
            JournalError::Unwritten { .. } => Some(UNWRITTEN_REMEDY),
            JournalError::PendingEntry { .. } => Some(PENDING_ENTRY_REMEDY),
            JournalError::NotMaterialized { .. } | JournalError::StillPending { .. } => {
                Some(NOT_MATERIALIZED_REMEDY)
            }
            JournalError::RevertConflict { .. } => Some(REVERT_CONFLICT_REMEDY),
            JournalError::Unconfirmed { .. } => Some(UNCONFIRMED_REMEDY),
            store if store.requires_store_reopen() => Some(REOPEN_REMEDY),
            _ => None,
        })
    }

    /// The failures of the journal in the chain of causes of `error`, the outermost first.
    fn journal_errors<'error>(
        error: &'error (dyn Error + 'static),
    ) -> impl Iterator<Item = &'error JournalError> {
        std::iter::successors(Some(error), |&cause| cause.source())
            .filter_map(|cause| cause.downcast_ref::<JournalError>())
    }

    /// The command that ends an entry which another program's change holds up.
    fn divergence_remedy(error: &(dyn Error + 'static)) -> Option<&'static str> {
        Self::journal_errors(error)
            .any(|journal| matches!(journal, JournalError::Recovery(_)))
            .then_some(DIVERGENCE_REMEDY)
    }

    /// The public refusal names the file. The advice has no part taken from its path.
    fn file_remedy(error: &(dyn Error + 'static)) -> Option<&'static str> {
        std::iter::successors(Some(error), |&cause| cause.source())
            .filter_map(|cause| cause.downcast_ref::<io::Error>())
            .find_map(FileChangeRefusal::carried_by)
            .map(|refusal| match refusal {
                FileChangeRefusal::HeldOpen { .. } => HELD_OPEN_REMEDY,
                FileChangeRefusal::ReadOnly { .. } => READ_ONLY_REMEDY,
                FileChangeRefusal::Denied { .. } => FILE_DENIED_REMEDY,
                FileChangeRefusal::RightsNotCarried { .. } => RIGHTS_NOT_CARRIED_REMEDY,
            })
    }

    fn native_code(error: &precision_operations::NativeProducerError) -> ErrorCode {
        use precision_operations::NativeProducerError;
        let mut cause: Option<&dyn Error> = Some(error);
        while let Some(source) = cause {
            if source
                .downcast_ref::<precision_resource_bounds::ResourceBoundError>()
                .is_some()
            {
                return ErrorCode::ResourceExhausted;
            }
            cause = source.source();
        }
        match error {
            NativeProducerError::ResponseMeasurement(cause) => cause
                .downcast_ref::<super::NativeResponseMeasurementError>()
                .map(super::NativeResponseMeasurementError::code)
                .or_else(|| cause.downcast_ref::<ConnectError>().map(|cause| cause.code))
                .unwrap_or(ErrorCode::Internal),
            NativeProducerError::PrepaidText(cause) => match cause {
                precision_resource_bounds::ResourceTextError::Resource(cause) => {
                    Self::resource_run_code(cause)
                }
                precision_resource_bounds::ResourceTextError::Allocation(_) => {
                    ErrorCode::ResourceExhausted
                }
                precision_resource_bounds::ResourceTextError::OwnerMismatch => ErrorCode::Internal,
            },
            NativeProducerError::RecipeAllocation(_)
            | NativeProducerError::HeldAboveRetentionBound { .. } => ErrorCode::ResourceExhausted,
            NativeProducerError::HumanSelectionRequired => ErrorCode::PermissionDenied,
            NativeProducerError::Selection(_)
            | NativeProducerError::Claim(_)
            | NativeProducerError::Producer(_) => ErrorCode::InvalidArgument,
            NativeProducerError::UnavailableProducer { .. }
            | NativeProducerError::ProducerChanged { .. }
            | NativeProducerError::RecipeChanged { .. }
            | NativeProducerError::Preparation(_)
            | NativeProducerError::PreparedIdentityChanged { .. }
            | NativeProducerError::Attestation(_)
            | NativeProducerError::Dependency(_)
            | NativeProducerError::RepeatedState { .. } => ErrorCode::FailedPrecondition,
            NativeProducerError::Coordination(source)
            | NativeProducerError::Qualification(
                precision_static_analysis::NativeQualificationError::Pass(source),
            ) => Self::stop_code(source),
            NativeProducerError::Certificate(precision_journal::DerivedError::Graph(source)) => {
                Self::stop_code(source)
            }
            NativeProducerError::DiagnosticFormat(_)
            | NativeProducerError::Identity(_)
            | NativeProducerError::Record(_)
            | NativeProducerError::ListingEmission(_)
            | NativeProducerError::Qualification(_)
            | NativeProducerError::Certificate(_)
            | NativeProducerError::UnacceptedInput
            | NativeProducerError::MissingPreparation => ErrorCode::Internal,
        }
    }

    fn stop_code(stop: &PassStop) -> ErrorCode {
        match stop {
            PassStop::DeadlineReached => ErrorCode::DeadlineExceeded,
            PassStop::Bound(_) => ErrorCode::ResourceExhausted,
            PassStop::ResourceAdmission(cause) => Self::resource_run_code(cause),
            PassStop::Failed(source) => {
                Self::hosted_source_code(source.as_ref()).unwrap_or(ErrorCode::Internal)
            }
        }
    }

    fn pass_code(failure: &PassFailure) -> ErrorCode {
        match failure.kind() {
            PassFailureKind::NotAdmitted(_) => ErrorCode::FailedPrecondition,
            PassFailureKind::Panicked { .. } | PassFailureKind::InFlightRecord(_) => {
                ErrorCode::Internal
            }
            PassFailureKind::BudgetExceeded { .. }
            | PassFailureKind::Stopped(PassStop::DeadlineReached) => ErrorCode::DeadlineExceeded,
            PassFailureKind::Stopped(PassStop::Bound(_)) => ErrorCode::ResourceExhausted,
            PassFailureKind::Stopped(PassStop::ResourceAdmission(cause)) => {
                Self::resource_run_code(cause)
            }
            PassFailureKind::Stopped(PassStop::Failed(source)) => {
                if let Some(code) = Self::hosted_source_code(source.as_ref()) {
                    return code;
                }
                if failure.identity().name() == LOAD_PASS_NAME {
                    ErrorCode::InvalidArgument
                } else {
                    ErrorCode::Internal
                }
            }
        }
    }

    fn hosted_source_code(source: &(dyn Error + 'static)) -> Option<ErrorCode> {
        if source.is::<precision_pass_host::CallCancelled>() {
            return Some(ErrorCode::Canceled);
        }
        if let Some(read) = source.downcast_ref::<precision_operations::InputReadError>() {
            return Some(match read {
                precision_operations::InputReadError::Read { source, .. } => {
                    Self::input_io_code(source)
                }
                precision_operations::InputReadError::Allocation(_) => ErrorCode::ResourceExhausted,
                precision_operations::InputReadError::InvalidReadLength { .. } => {
                    ErrorCode::Internal
                }
            });
        }
        if let Some(operation) = source.downcast_ref::<OperationError>() {
            return Some(Self::code(operation));
        }
        if let Some(native) = source.downcast_ref::<precision_operations::NativeProducerError>() {
            return Some(Self::native_code(native));
        }
        if let Some(native) = source.downcast_ref::<precision_journal::NativePreparationError>() {
            return Some(Self::native_preparation_code(native));
        }
        if let Some(journal) = source.downcast_ref::<JournalError>() {
            return Some(Self::journal_code(journal));
        }
        match source.downcast_ref::<precision_operations::StaticCacheError>() {
            Some(precision_operations::StaticCacheError::Native(native)) => {
                Some(Self::native_preparation_code(native))
            }
            Some(precision_operations::StaticCacheError::Journal(journal)) => {
                Some(Self::journal_code(journal))
            }
            _ => None,
        }
    }

    fn native_preparation_code(error: &precision_journal::NativePreparationError) -> ErrorCode {
        use precision_journal::NativePreparationError;
        match error {
            NativePreparationError::Attestation(_) | NativePreparationError::RecipeInput { .. } => {
                ErrorCode::FailedPrecondition
            }
            NativePreparationError::Claim(_) | NativePreparationError::Producer(_) => {
                ErrorCode::InvalidArgument
            }
            NativePreparationError::Qualification(
                precision_static_analysis::NativeQualificationError::Pass(stop),
            ) => Self::stop_code(stop),
            NativePreparationError::Qualification(_)
            | NativePreparationError::Identity(_)
            | NativePreparationError::Record(_) => ErrorCode::Internal,
        }
    }

    fn input_io_code(source: &io::Error) -> ErrorCode {
        match source.kind() {
            io::ErrorKind::NotFound => ErrorCode::NotFound,
            io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
            _ => ErrorCode::FailedPrecondition,
        }
    }

    fn resource_run_code(cause: &precision_resource_bounds::ResourceRunError) -> ErrorCode {
        use precision_resource_bounds::{ResourceBound, ResourceRunError};
        match cause {
            ResourceRunError::Stopped {
                bound: ResourceBound::PassTimeBudget,
            } => ErrorCode::DeadlineExceeded,
            ResourceRunError::Resource(_) | ResourceRunError::Stopped { .. } => {
                ErrorCode::ResourceExhausted
            }
            ResourceRunError::Undeclared { .. }
            | ResourceRunError::IdentityRequired { .. }
            | ResourceRunError::PayloadUnitRequired { .. }
            | ResourceRunError::TimeBudgetMismatch { .. }
            | ResourceRunError::DeadlineOriginMismatch
            | ResourceRunError::MemoryAccountMismatch
            | ResourceRunError::EntryAccountMismatch => ErrorCode::Internal,
        }
    }

    /// The code of a write that the store did not confirm, `None` for any other failure.
    fn unconfirmed_write_code(error: &JournalError) -> Option<ErrorCode> {
        match error {
            // The entry may be durable: the caller learns that the outcome is not known.
            JournalError::CommitUncertain { .. } if error.requires_store_reopen() => {
                Some(ErrorCode::Unknown)
            }
            JournalError::Unconfirmed { .. }
            | JournalError::Store(precision_store::StoreError::ReopenRequired) => {
                Some(ErrorCode::FailedPrecondition)
            }
            _ => None,
        }
    }

    fn journal_code(error: &JournalError) -> ErrorCode {
        if let Some(code) = Self::unconfirmed_write_code(error) {
            return code;
        }
        match error {
            JournalError::Cache(precision_journal::CacheError::Bound(_)) => {
                ErrorCode::ResourceExhausted
            }
            JournalError::EntityFile(precision_project_format::EntityFileError::Bound(_))
            | JournalError::ManifestRefused(precision_project_format::ManifestError::Bound(_))
            | JournalError::ConflictFile(precision_project_format::ConflictFileError::File(
                precision_project_format::RecordFileError::Bound(_),
            ))
            | JournalError::PhysicalFileRead {
                source: precision_project_format::ReadError::Bound(_),
                ..
            }
            | JournalError::Derived(
                precision_journal::DerivedError::Bound(_)
                | precision_journal::DerivedError::MetadataPageAllocation { .. }
                | precision_journal::DerivedError::CatalogPlanAllocation { .. }
                | precision_journal::DerivedError::SourceScratch(_)
                | precision_journal::DerivedError::Projection(
                    precision_wire_model::ProjectionError::Scratch(_),
                )
                | precision_journal::DerivedError::IdentitySource(
                    precision_binary_model::InputIdentitySourceError::Scratch(_)
                    | precision_binary_model::InputIdentitySourceError::Projection(
                        precision_wire_model::ProjectionError::Scratch(_),
                    ),
                )
                | precision_journal::DerivedError::DecimalSource(
                    precision_decimal_integer::DecimalSourceError::Scratch(_)
                    | precision_decimal_integer::DecimalSourceError::Projection(
                        precision_wire_model::ProjectionError::Scratch(_),
                    ),
                )
                | precision_journal::DerivedError::NamespaceUnverified { .. }
                | precision_journal::DerivedError::CatalogOverLimit(_)
                | precision_journal::DerivedError::ClaimAdmission { .. },
            )
            | JournalError::ConflictReviewRecordTooLarge { .. }
            | JournalError::DecisionClaimTooLarge { .. }
            | JournalError::ReadCertificateAllocation(_)
            | JournalError::NativeReturnFactsAllocation(_) => ErrorCode::ResourceExhausted,
            JournalError::ScopedResolution(source) => match source.as_ref() {
                precision_claims::ResolutionAdmissionError::Allocation(_) => {
                    ErrorCode::ResourceExhausted
                }
                precision_claims::ResolutionAdmissionError::Stopped(cause) => {
                    Self::journal_code(cause)
                }
                _ => ErrorCode::Internal,
            },
            JournalError::Policy(_) => ErrorCode::InvalidArgument,
            JournalError::ConflictReviewEvidence(source) => match source.as_ref() {
                precision_claims::ConflictAcknowledgementError::Resolution(_) => {
                    ErrorCode::InvalidArgument
                }
                _ => ErrorCode::Internal,
            },
            JournalError::AnalysisViewChanged(_)
            | JournalError::FamilyGenerationViewChanged(_)
            | JournalError::ConflictReviewAnalysisChanged { .. }
            | JournalError::RevertConflict { .. }
            | JournalError::PreImageDiverged(_)
            | JournalError::ConflictReviewChanged { .. }
            | JournalError::Derived(precision_journal::DerivedError::StaleCursor) => {
                ErrorCode::Aborted
            }
            JournalError::NoSuchEntry { .. }
            | JournalError::UnknownClaim { .. }
            | JournalError::UnknownConflict { .. }
            | JournalError::Derived(precision_journal::DerivedError::MissingNamespace { .. }) => {
                ErrorCode::NotFound
            }
            JournalError::Derived(
                precision_journal::DerivedError::NotPendingDrift { .. }
                | precision_journal::DerivedError::NotPendingRecovery { .. }
                | precision_journal::DerivedError::RecoveryCandidateChanged { .. }
                | precision_journal::DerivedError::RecoveryEvidenceChanged { .. },
            )
            | JournalError::Unwritten { .. }
            | JournalError::PendingEntry { .. }
            | JournalError::StillPending { .. }
            | JournalError::NotMaterialized { .. }
            | JournalError::Unreplaceable { .. }
            | JournalError::Recovery(_)
            | JournalError::NoDivergence
            | JournalError::MissingReviewedManifest
            | JournalError::DivergenceChanged
            | JournalError::StoreLayoutNotRefused { .. } => ErrorCode::FailedPrecondition,
            JournalError::ClaimNotOwned { .. }
            | JournalError::DivergenceChoiceRequiresHuman
            | JournalError::StoreLayoutLiftRequiresHuman => ErrorCode::PermissionDenied,
            refusal if refusal.is_store_layout_refusal() => ErrorCode::FailedPrecondition,
            JournalError::Derived(precision_journal::DerivedError::Graph(source)) => {
                Self::stop_code(source)
            }
            _ => ErrorCode::Internal,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use connectrpc::ErrorCode;
    use precision_binary_model::InputIdentity;
    use precision_journal::{JournalError, Sequence};
    use precision_operations::OperationError;

    use super::ErrorCodes;
    use crate::errors::test_error_log::TestErrorLog;

    #[test]
    fn request_scope_frame_failure_is_internal_and_keeps_its_cause() {
        let error = OperationError::from(
            precision_resource_bounds::RootResourceScopeError::FrameReleaseExceedsReservation {
                requested: 17,
            },
        );
        assert_eq!(ErrorCodes::code(&error), ErrorCode::Internal);
        assert!(matches!(
            error
                .source()
                .and_then(|source| source
                    .downcast_ref::<precision_resource_bounds::RootResourceScopeError>()),
            Some(
                precision_resource_bounds::RootResourceScopeError::FrameReleaseExceedsReservation {
                    requested: 17
                }
            )
        ));
    }

    #[test]
    fn source_scratch_refusals_keep_the_resource_code_and_cause() {
        let refusals = [
            precision_journal::DerivedError::SourceScratch(precision_wire_model::ScratchRefusal),
            precision_journal::DerivedError::Projection(
                precision_wire_model::ProjectionError::Scratch(
                    precision_wire_model::ScratchRefusal,
                ),
            ),
            precision_journal::DerivedError::IdentitySource(
                precision_binary_model::InputIdentitySourceError::Scratch(
                    precision_wire_model::ScratchRefusal,
                ),
            ),
            precision_journal::DerivedError::DecimalSource(
                precision_decimal_integer::DecimalSourceError::Scratch(
                    precision_wire_model::ScratchRefusal,
                ),
            ),
            precision_journal::DerivedError::DecimalSource(
                precision_decimal_integer::DecimalSourceError::Projection(
                    precision_wire_model::ProjectionError::Scratch(
                        precision_wire_model::ScratchRefusal,
                    ),
                ),
            ),
            precision_journal::DerivedError::IdentitySource(
                precision_binary_model::InputIdentitySourceError::Projection(
                    precision_wire_model::ProjectionError::Scratch(
                        precision_wire_model::ScratchRefusal,
                    ),
                ),
            ),
        ];
        for refusal in refusals {
            let operation = OperationError::from(JournalError::Derived(refusal));
            assert_eq!(ErrorCodes::code(&operation), ErrorCode::ResourceExhausted);
            let mut source: Option<&dyn Error> = Some(&operation);
            assert!(
                std::iter::from_fn(|| {
                    let current = source?;
                    source = current.source();
                    Some(current)
                })
                .any(<dyn Error>::is::<precision_wire_model::ScratchRefusal>)
            );
        }
        let protocol = OperationError::from(JournalError::Derived(
            precision_journal::DerivedError::Projection(
                precision_wire_model::ProjectionError::ZeroRoot,
            ),
        ));
        assert_eq!(ErrorCodes::code(&protocol), ErrorCode::Internal);
    }

    #[test]
    fn certificate_allocations_keep_resource_code_and_allocator_cause() {
        let allocation = || Vec::<u8>::new().try_reserve_exact(usize::MAX).unwrap_err();
        let refusals = [
            JournalError::ReadCertificateAllocation(allocation()),
            JournalError::ScopedResolution(Box::new(
                precision_claims::ResolutionAdmissionError::Allocation(allocation()),
            )),
        ];
        for refusal in refusals {
            let operation = OperationError::from(refusal);
            assert_eq!(ErrorCodes::code(&operation), ErrorCode::ResourceExhausted);
            let mut source: Option<&dyn Error> = Some(&operation);
            assert!(
                std::iter::from_fn(|| {
                    let current = source?;
                    source = current.source();
                    Some(current)
                })
                .any(<dyn Error>::is::<std::collections::TryReserveError>)
            );
        }
    }

    #[test]
    fn admitted_position_allocations_keep_resource_code_and_allocator_cause() {
        let allocation = || Vec::<u8>::new().try_reserve_exact(usize::MAX).unwrap_err();
        let refusals = [
            precision_journal::DerivedError::MetadataPageAllocation {
                entries: u64::MAX,
                source: allocation(),
            },
            precision_journal::DerivedError::CatalogPlanAllocation {
                source: allocation(),
            },
        ];
        for refusal in refusals {
            let operation = OperationError::from(JournalError::Derived(refusal));
            assert_eq!(ErrorCodes::code(&operation), ErrorCode::ResourceExhausted);
            let mut source: Option<&dyn Error> = Some(&operation);
            assert!(
                std::iter::from_fn(|| {
                    let current = source?;
                    source = current.source();
                    Some(current)
                })
                .any(|cause| cause
                    .downcast_ref::<std::collections::TryReserveError>()
                    .is_some())
            );
        }
    }

    #[test]
    fn candidate_catalog_refusals_have_complete_finite_public_widths() {
        use precision_journal::{CatalogFigure, CatalogRefusal, DerivedError};

        for (figure, expected_name, expected_bytes) in [
            (CatalogFigure::Namespaces, "namespaces (N)", 297),
            (
                CatalogFigure::ReservedBytes,
                "output and reserved bytes (W)",
                312,
            ),
            (CatalogFigure::OutputBytes, "output bytes (O)", 299),
        ] {
            let refusal = CatalogRefusal {
                figure,
                configured_limit: u64::MAX - 1,
                ceiling: u64::MAX - 1,
                before: u64::MAX - 1,
                attempted: u64::MAX,
            };
            let operation = OperationError::from(JournalError::Derived(
                DerivedError::CatalogOverLimit(refusal),
            ));
            assert_eq!(ErrorCodes::code(&operation), ErrorCode::ResourceExhausted);
            let message = ErrorCodes::diagnostic(&operation).to_string();
            let expected = format!(
                "the journal failed: derived catalog operation refused: the derived catalogue declines a write that takes its {expected_name} to 18446744073709551615: 18446744073709551614 before, a ceiling of 18446744073709551614 from the configured limit of 18446744073709551614 or the 18446744073709551614 it held"
            );
            assert_eq!(message, expected);
            assert_eq!(message.len(), expected_bytes);
            let journal = operation
                .source()
                .unwrap()
                .downcast_ref::<JournalError>()
                .unwrap();
            let derived = journal
                .source()
                .unwrap()
                .downcast_ref::<DerivedError>()
                .unwrap();
            let DerivedError::CatalogOverLimit(actual) = derived else {
                panic!("expected original catalogue refusal");
            };
            assert_eq!(*actual, refusal);
            assert!(derived.source().is_none());
            println!("candidate catalogue {figure:?}: public bytes={expected_bytes}");
        }
    }

    #[test]
    fn physical_file_bounds_keep_the_public_code_and_concrete_read_cause() {
        use precision_project_format::ReadError;
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        let bound = ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectFileSize,
            limit: 3,
            attempted: 4,
        };
        let path = std::path::PathBuf::from("precision/entity.jsonl");
        let error = JournalError::PhysicalFileRead {
            path: path.clone(),
            source: ReadError::Bound(bound),
        };
        let response = ErrorCodes::of(OperationError::from(error));
        assert_eq!(response.code, ErrorCode::ResourceExhausted);
        let operation = response
            .source()
            .unwrap()
            .downcast_ref::<OperationError>()
            .unwrap();
        let journal = operation
            .source()
            .unwrap()
            .downcast_ref::<JournalError>()
            .unwrap();
        assert!(
            matches!(journal, JournalError::PhysicalFileRead { path: found, .. } if found == &path)
        );
        let read = journal
            .source()
            .unwrap()
            .downcast_ref::<ReadError>()
            .unwrap();
        assert_eq!(
            read.source().unwrap().downcast_ref::<ResourceBoundError>(),
            Some(&bound)
        );
    }

    #[derive(Debug, bon::Builder)]
    struct HostedCacheBound {
        identity: precision_pass_host::PassIdentity,
        bound: precision_resource_bounds::ResourceBoundError,
    }

    impl precision_pass_host::Pass for HostedCacheBound {
        type Output = ();

        fn identity(&self) -> &precision_pass_host::PassIdentity {
            &self.identity
        }

        fn run(
            &self,
            _: &precision_pass_host::PassContext,
        ) -> Result<std::ops::ControlFlow<()>, precision_pass_host::PassStop> {
            Err(precision_pass_host::PassStop::failed(
                precision_operations::StaticCacheError::Journal(JournalError::Cache(
                    precision_journal::CacheError::Bound(self.bound),
                )),
            ))
        }
    }

    #[test]
    fn a_pass_stopped_by_the_cancellation_of_its_call_is_canceled_and_not_internal() {
        let host = precision_pass_host::PassHost::builder()
            .bounds(precision_resource_bounds::ResourceBounds::default())
            .selection(precision_pass_host::PassSelection::normal())
            .record(std::sync::Arc::new(
                precision_pass_host::MemoryInFlightRecord::new(),
            ))
            .build();
        let pass = HostedCacheBound::builder()
            .identity(
                precision_pass_host::PassIdentity::built_in(
                    precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME,
                )
                .unwrap(),
            )
            .bound(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::PassMemory,
                    limit: 0,
                    attempted: 1,
                },
            )
            .build();
        let call = precision_pass_host::Cancellation::new();
        call.request();
        let failure = call
            .enter(|| {
                host.run_with(
                    &pass,
                    precision_pass_host::PassTrigger::Requested,
                    |context| context.checkpoint().map(std::ops::ControlFlow::Continue),
                )
            })
            .unwrap_err();

        let response = ErrorCodes::of(OperationError::Pass(Box::new(failure).into()));

        assert_eq!(response.code, ErrorCode::Canceled);
    }

    #[test]
    fn hosted_cache_bounds_reach_public_resource_exhaustion_with_walkable_sources() {
        let host = precision_pass_host::PassHost::builder()
            .bounds(precision_resource_bounds::ResourceBounds::default())
            .selection(precision_pass_host::PassSelection::normal())
            .record(std::sync::Arc::new(
                precision_pass_host::MemoryInFlightRecord::new(),
            ))
            .build();
        for bound in [
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: precision_resource_bounds::ResourceBound::DerivedCacheSize,
                limit: 1,
                attempted: 2,
            },
            precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                bound: precision_resource_bounds::ResourceBound::PassMemory,
                current: u64::MAX,
                additional: 1,
            },
        ] {
            let pass = HostedCacheBound::builder()
                .identity(
                    precision_pass_host::PassIdentity::built_in(
                        precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME,
                    )
                    .unwrap(),
                )
                .bound(bound)
                .build();
            let failure = host
                .run(&pass, precision_pass_host::PassTrigger::Requested)
                .unwrap_err();
            let response = ErrorCodes::of(OperationError::Pass(Box::new(failure).into()));
            assert_eq!(response.code, ErrorCode::ResourceExhausted);
            let mut cause = response.source();
            let mut retained = false;
            while let Some(source) = cause {
                if let Some(leaf) =
                    source.downcast_ref::<precision_resource_bounds::ResourceBoundError>()
                {
                    assert_eq!(*leaf, bound);
                    retained = true;
                }
                cause = source.source();
            }
            assert!(retained);
        }
    }

    #[test]
    fn cache_limits_and_integrity_keep_distinct_codes_and_typed_causes() {
        use precision_journal::CacheError;
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        let bound = ResourceBoundError::LimitReached {
            bound: ResourceBound::DerivedCacheSize,
            limit: 1,
            attempted: 2,
        };
        for (error, code) in [
            (
                JournalError::Cache(CacheError::Bound(bound)),
                ErrorCode::ResourceExhausted,
            ),
            (
                JournalError::Cache(CacheError::DamagedStamp {
                    publication: InputIdentity::of_content(b"publication"),
                    content: InputIdentity::of_content(b"content"),
                    source: precision_project_format::RecordError::MemberNameMissing,
                }),
                ErrorCode::FailedPrecondition,
            ),
            (
                JournalError::SequenceKeyEncoding { key: vec![255] },
                ErrorCode::Internal,
            ),
        ] {
            let response = ErrorCodes::of(OperationError::from(error));
            assert_eq!(response.code, code);
            let operation = response
                .source()
                .unwrap()
                .downcast_ref::<OperationError>()
                .unwrap();
            let journal = operation
                .source()
                .unwrap()
                .downcast_ref::<JournalError>()
                .unwrap();
            match journal {
                JournalError::Cache(cache) => {
                    assert!(matches!(
                        cache,
                        CacheError::Bound(_) | CacheError::DamagedStamp { .. }
                    ));
                    if matches!(cache, CacheError::Bound(_)) {
                        assert!(
                            cache
                                .source()
                                .unwrap()
                                .downcast_ref::<ResourceBoundError>()
                                .is_some()
                        );
                    }
                }
                JournalError::SequenceKeyEncoding { key } => assert_eq!(key, &[255]),
                other => panic!("unexpected journal cause: {other:?}"),
            }
        }
    }

    #[test]
    fn an_internal_operation_retains_and_logs_the_full_typed_cause() {
        let log = TestErrorLog::default();
        let error = OperationError::State {
            path: "private/state.json".into(),
            source: std::io::Error::other("private storage failure"),
        };

        let connect = log.capture(|| ErrorCodes::of(error));

        assert_eq!(connect.code, ErrorCode::Internal);
        assert_eq!(connect.message.as_deref(), Some("internal server error"));
        let source = connect
            .source()
            .unwrap()
            .downcast_ref::<OperationError>()
            .unwrap();
        assert!(matches!(source, OperationError::State { .. }));
        assert_eq!(
            source.source().unwrap().to_string(),
            "private storage failure"
        );
        assert!(log.text().contains("private/state.json"));
        assert!(log.text().contains("private storage failure"));
        assert!(log.text().contains("State"));
    }

    #[test]
    fn an_input_the_project_does_not_hold_is_not_found() {
        let error = OperationError::InputNotLoaded {
            input: InputIdentity::of_content(b"x"),
        };

        assert_eq!(ErrorCodes::code(&error), ErrorCode::NotFound);
    }

    #[test]
    fn claim_ownership_and_policy_origin_have_distinct_public_error_codes() {
        let element = precision_claims::Element::new(
            InputIdentity::of_content(b"owner"),
            precision_binary_model::StageAddress::RuntimeImage(
                precision_binary_model::VirtualAddress::new(1),
            ),
        );
        let claim = precision_claims::ClaimId::from_digest([1; 32]);
        for (error, code) in [
            (
                OperationError::from(JournalError::Policy(
                    precision_claims::PolicyError::CombinerMismatch {
                        kind: precision_claims::FactKind::Comment,
                        combiner: precision_claims::Combiner::PickOne,
                    },
                )),
                ErrorCode::InvalidArgument,
            ),
            (
                OperationError::PolicyRequiresHuman,
                ErrorCode::PermissionDenied,
            ),
            (
                OperationError::from(precision_project::ProjectError::Journal(
                    precision_journal::JournalError::ClaimNotOwned { element, claim },
                )),
                ErrorCode::PermissionDenied,
            ),
            (
                OperationError::from(precision_project::ProjectError::Journal(
                    precision_journal::JournalError::UnknownClaim { element, claim },
                )),
                ErrorCode::NotFound,
            ),
        ] {
            assert_eq!(ErrorCodes::code(&error), code);
            let response = ErrorCodes::of(error);
            assert_eq!(response.code, code);
            assert!(
                response
                    .source()
                    .unwrap()
                    .downcast_ref::<OperationError>()
                    .is_some()
            );
        }
    }

    #[test]
    fn conflict_admission_refusals_have_distinct_codes_and_preserved_typed_sources() {
        let conflict = "ab".repeat(32).parse().unwrap();
        let expected = "cd".repeat(32).parse().unwrap();
        let found = "ef".repeat(32).parse().unwrap();
        for (error, code) in [
            (
                OperationError::ConflictRequiresHuman,
                ErrorCode::PermissionDenied,
            ),
            (
                OperationError::ConflictRevisionChanged {
                    conflict,
                    expected,
                    found,
                },
                ErrorCode::Aborted,
            ),
            (
                OperationError::from(JournalError::UnknownConflict { conflict }),
                ErrorCode::NotFound,
            ),
            (
                OperationError::from(JournalError::ConflictReviewChanged { conflict }),
                ErrorCode::Aborted,
            ),
            (
                OperationError::from(JournalError::ConflictFile(
                    precision_project_format::ConflictFileError::File(
                        precision_project_format::RecordFileError::Bound(
                            precision_resource_bounds::ResourceBoundError::LimitReached {
                                bound: precision_resource_bounds::ResourceBound::ProjectRecordCount,
                                limit: 1,
                                attempted: 2,
                            },
                        ),
                    ),
                )),
                ErrorCode::ResourceExhausted,
            ),
        ] {
            let response = ErrorCodes::of(error);
            assert_eq!(response.code, code);
            assert!(
                response
                    .source()
                    .unwrap()
                    .downcast_ref::<OperationError>()
                    .is_some()
            );
        }
    }

    #[test]
    fn caller_action_refusals_are_invalid_arguments_with_walkable_causes() {
        let response = ErrorCodes::of(OperationError::from(
            precision_project::ProjectError::Journal(JournalError::ConflictReviewEvidence(
                Box::new(precision_claims::ConflictAcknowledgementError::Resolution(
                    precision_claims::ConflictResolutionError::EmptyClaims,
                ))
                .into(),
            )),
        ));
        assert_eq!(response.code, ErrorCode::InvalidArgument);
        let mut cause = response.source();
        let mut retained = false;
        while let Some(error) = cause {
            if let Some(leaf) = error.downcast_ref::<precision_claims::ConflictResolutionError>() {
                assert!(matches!(
                    leaf,
                    precision_claims::ConflictResolutionError::EmptyClaims
                ));
                retained = true;
            }
            cause = error.source();
        }
        assert!(retained);
    }

    #[test]
    fn unsuitable_resolution_choices_preserve_their_typed_leaf() {
        let response = ErrorCodes::of(OperationError::ConflictResolutionChoice(
            precision_operations::ConflictResolutionChoiceError::EmptyAliases,
        ));
        assert_eq!(response.code, ErrorCode::InvalidArgument);
        let operation = response
            .source()
            .unwrap()
            .downcast_ref::<OperationError>()
            .unwrap();
        assert_eq!(
            operation
                .source()
                .unwrap()
                .downcast_ref::<precision_operations::ConflictResolutionChoiceError>(),
            Some(&precision_operations::ConflictResolutionChoiceError::EmptyAliases)
        );
    }

    #[test]
    fn a_change_that_cannot_be_undone_is_a_failed_precondition() {
        for error in [
            OperationError::NothingToUndo,
            OperationError::NothingToRedo,
            OperationError::AlreadyUndone {
                sequence: Sequence::new(1),
            },
        ] {
            assert_eq!(ErrorCodes::code(&error), ErrorCode::FailedPrecondition);
        }
    }

    #[test]
    fn each_refusal_of_an_undo_or_a_redo_has_its_code_and_names_the_next_step() {
        let sequence = Sequence::new(5);
        let conflict = JournalError::RevertConflict {
            target: sequence,
            file: precision_project_format::ProjectFile::Manifest,
        };
        for (error, code, remedy) in [
            (
                OperationError::EntryNotOwned { sequence },
                ErrorCode::PermissionDenied,
                super::ENTRY_NOT_OWNED_REMEDY,
            ),
            (
                OperationError::RevertNotOwned {
                    sequence,
                    revert: Sequence::new(6),
                    author: precision_operations::RevertAuthor::Human,
                },
                ErrorCode::PermissionDenied,
                super::REVERT_NOT_OWNED_REMEDY,
            ),
            (
                OperationError::OwnEditNotUndoable {
                    sequence,
                    revert: Sequence::new(6),
                    author: precision_operations::RevertAuthor::Human,
                },
                ErrorCode::FailedPrecondition,
                super::REVERT_NOT_OWNED_REMEDY,
            ),
            (
                OperationError::OwnUndoNotRedoable {
                    sequence,
                    revert: Sequence::new(6),
                    author: precision_operations::RevertAuthor::NotRecordedAsCaller,
                },
                ErrorCode::FailedPrecondition,
                super::REVERT_NOT_OWNED_REMEDY,
            ),
            (
                OperationError::InputInUse {
                    sequence,
                    input: InputIdentity::of_content(b"loaded"),
                    claims: 3,
                },
                ErrorCode::FailedPrecondition,
                super::INPUT_IN_USE_REMEDY,
            ),
            (
                OperationError::NoOwnedEditToUndo,
                ErrorCode::FailedPrecondition,
                super::NOTHING_OWNED_REMEDY,
            ),
            (
                OperationError::NoOwnedUndoToRedo,
                ErrorCode::FailedPrecondition,
                super::NOTHING_OWNED_REMEDY,
            ),
            (
                OperationError::from(precision_project::ProjectError::Journal(conflict)),
                ErrorCode::Aborted,
                super::REVERT_CONFLICT_REMEDY,
            ),
        ] {
            let response = ErrorCodes::of(error);
            assert_eq!(response.code, code);
            let step = crate::errors::with_remedy(connectrpc::ConnectError::new(code, ""), remedy);
            assert_eq!(response.details.len(), 1);
            assert_eq!(response.details[0].value, step.details[0].value);
        }
    }

    #[test]
    fn a_refused_file_change_tells_the_caller_the_file_and_what_to_do() {
        let path = std::path::PathBuf::from("project.json");
        let refusal = precision_project_format::FileChangeRefusal::HeldOpen {
            path: path.clone(),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        };
        let materialization = JournalError::Materialization {
            sequence: precision_journal::Sequence::new(1),
            path,
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, refusal),
        };
        let failure =
            OperationError::from(precision_project::ProjectError::Journal(materialization));

        assert_eq!(ErrorCodes::code(&failure), ErrorCode::FailedPrecondition);
        let message = ErrorCodes::public_message(&failure);
        assert!(message.contains("project.json"), "{message}");
        assert!(message.contains("close that program"), "{message}");
        assert_eq!(
            ErrorCodes::file_remedy(&failure),
            Some(super::HELD_OPEN_REMEDY)
        );
    }

    #[test]
    fn a_recorded_and_unwritten_entry_is_named_to_the_caller_and_is_not_an_internal_error() {
        let held = || {
            let path = std::path::PathBuf::from("project.json");
            let refusal = precision_project_format::FileChangeRefusal::HeldOpen {
                path: path.clone(),
                source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
            };
            Box::new(JournalError::Materialization {
                sequence: Sequence::new(1),
                path,
                source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, refusal),
            })
        };
        let cases = [
            (
                JournalError::Unwritten {
                    sequence: Sequence::new(1),
                    source: held().into(),
                },
                "do not give it again",
            ),
            (
                JournalError::PendingEntry {
                    sequence: Sequence::new(1),
                    source: held().into(),
                },
                "this command is not recorded",
            ),
        ];
        for (error, statement) in cases {
            let failure = OperationError::from(precision_project::ProjectError::Journal(error));

            assert_eq!(ErrorCodes::code(&failure), ErrorCode::FailedPrecondition);
            let message = ErrorCodes::public_message(&failure);
            for part in [statement, "entry 1", "project.json", "close that program"] {
                assert!(message.contains(part), "{part}: {message}");
            }
        }
        let later = OperationError::from(JournalError::NotMaterialized {
            sequence: Sequence::new(1),
        });
        assert_eq!(ErrorCodes::code(&later), ErrorCode::FailedPrecondition);
        assert_eq!(
            ErrorCodes::journal_remedy(&later),
            Some(super::NOT_MATERIALIZED_REMEDY)
        );
    }

    #[test]
    fn the_message_carries_the_chain_of_causes() {
        let error = OperationError::InputUnreadable {
            path: "missing.exe".into(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"),
        };

        let connect = ErrorCodes::of(error);

        assert_eq!(connect.code, ErrorCode::NotFound);
        assert!(
            connect
                .message
                .as_deref()
                .unwrap_or_default()
                .contains("no such file"),
            "{connect:?}"
        );
    }
}

#[cfg(test)]
mod code_capacity_tests {
    use super::*;

    #[test]
    fn every_canonical_connect_token_fits_the_shared_finite_capacity() {
        let codes = [
            "canceled",
            "unknown",
            "invalid_argument",
            "deadline_exceeded",
            "not_found",
            "already_exists",
            "permission_denied",
            "resource_exhausted",
            "failed_precondition",
            "aborted",
            "out_of_range",
            "unimplemented",
            "internal",
            "unavailable",
            "data_loss",
            "unauthenticated",
        ];
        let mut longest = 0;
        for token in codes {
            let parsed: ErrorCode = token.parse().unwrap();
            assert_eq!(parsed.as_str(), token);
            longest = longest.max(token.len() as u64);
            assert!(token.len() as u64 <= ErrorCodes::maximum_code_bytes());
        }
        assert_eq!(ErrorCodes::maximum_code_bytes(), longest);
        assert_eq!(longest, 19);
    }

    /// The remedy the first detail of `response` carries.
    fn remedy_of(response: &connectrpc::ConnectError) -> String {
        use base64::Engine as _;
        use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
        use buffa::Message as _;
        use precision_contract::precision::operation::v1::RefusalRemedy;

        let value = response.details[0].value.as_deref().unwrap();
        let bytes = STANDARD_NO_PAD
            .decode(value)
            .or_else(|_| STANDARD.decode(value))
            .unwrap();
        RefusalRemedy::decode_from_slice(&bytes).unwrap().remedy
    }

    fn lost_backend() -> precision_store::CommitError {
        precision_store::CommitError::new(precision_store::BackendError::new(
            std::io::Error::other("gone"),
        ))
    }

    #[test]
    fn a_commit_that_may_be_durable_is_told_to_the_caller_with_what_to_do() {
        let cases = [
            (
                JournalError::CommitUncertain {
                    sequence: Some(precision_journal::Sequence::new(1)),
                    source: lost_backend(),
                },
                ErrorCode::Unknown,
                "outcome is unknown",
            ),
            (
                JournalError::Store(precision_store::StoreError::ReopenRequired),
                ErrorCode::FailedPrecondition,
                "",
            ),
        ];
        for (error, code, statement) in cases {
            let failure = OperationError::from(precision_project::ProjectError::Journal(error));

            let response = ErrorCodes::of(failure);

            assert_eq!(response.code, code);
            let message = response.message.as_deref().unwrap();
            assert_ne!(message, "internal server error");
            assert!(message.contains(statement), "{message}");
            let remedy = remedy_of(&response);
            assert!(remedy.contains("Reopen the project"), "{remedy}");
        }
    }

    #[test]
    fn a_file_another_program_changed_names_the_command_that_ends_the_pending_entry() {
        let diverged = || {
            Box::new(JournalError::from(
                precision_journal::RecoveryConflict::BaseMoved {
                    sequence: precision_journal::Sequence::new(1),
                    recorded: None,
                    current: None,
                },
            ))
        };
        for error in [
            JournalError::Unwritten {
                sequence: precision_journal::Sequence::new(1),
                source: diverged().into(),
            },
            JournalError::PendingEntry {
                sequence: precision_journal::Sequence::new(1),
                source: diverged().into(),
            },
        ] {
            let failure = OperationError::from(precision_project::ProjectError::Journal(error));

            let response = ErrorCodes::of(failure);

            assert_eq!(response.code, ErrorCode::FailedPrecondition);
            let remedy = remedy_of(&response);
            for part in ["close the daemon", "precision recover-files"] {
                assert!(remedy.contains(part), "{part}: {remedy}");
            }
            assert!(!remedy.contains("next change writes"), "{remedy}");
        }
    }
}
