use std::error::Error;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use connectrpc::{ConnectError, ErrorCode};
use precision_operations::{OperationError, RecomputeFailure};
use precision_pass_host::PassContext;
use precision_resource_bounds::{LiveMemoryReservation, ResourceBoundError};
use serde::ser::{Serialize, SerializeStruct, Serializer};

use crate::ErrorCodes;
use crate::request_response_error::RequestResponseError;

use super::TerminalStorageError;
use super::admitted_bytes::{requested, reserve};

enum Cause {
    Operation(OperationError),
    Batch(RecomputeFailure),
    Offer(RequestResponseError),
    Canceled,
}

impl Cause {
    fn code(&self) -> ErrorCode {
        match self {
            Self::Operation(cause) => ErrorCodes::code(cause),
            Self::Batch(cause) => ErrorCodes::code(&cause.cause),
            Self::Offer(_) => ErrorCode::ResourceExhausted,
            Self::Canceled => ErrorCode::Canceled,
        }
    }

    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Operation(cause) => Some(cause),
            Self::Batch(cause) => Some(cause),
            Self::Offer(cause) => Some(cause),
            Self::Canceled => None,
        }
    }
}

/// One preadmitted terminal cause from the original recompute operation.
pub(crate) struct RecomputeDiagnostic {
    cause: OnceLock<Cause>,
    admitted: AtomicBool,
    storage: LiveMemoryReservation,
}

impl RecomputeDiagnostic {
    pub(super) fn prepare(context: &PassContext) -> Result<Arc<Self>, TerminalStorageError> {
        let bytes = precision_resource_bounds::arc_allocation_requested_bytes::<Self>()
            .and_then(|allocation| allocation.checked_add(size_of::<Self>()))
            .ok_or(TerminalStorageError::Layout)?;
        let storage = reserve(context, requested(bytes)?)?;
        let construction = requested(size_of::<Self>())?;
        let mut shared = Arc::new(Self {
            cause: OnceLock::new(),
            admitted: AtomicBool::new(false),
            storage,
        });
        let released = Arc::get_mut(&mut shared)
            .ok_or(TerminalStorageError::MissingRegistration)?
            .storage
            .try_shrink(construction)?;
        if !released {
            return Err(TerminalStorageError::MissingRegistration);
        }
        Ok(shared)
    }

    fn select(self: &Arc<Self>, cause: Cause) -> ConnectError {
        let selected = self.cause.get_or_init(|| cause);
        let mut error =
            ConnectError::new(selected.code(), String::new()).with_shared_source(self.clone());
        error.message = None;
        error
    }

    pub(crate) fn operation(self: &Arc<Self>, cause: OperationError) -> ConnectError {
        self.select(Cause::Operation(cause))
    }

    pub(crate) fn map_operation(
        diagnostic: Option<&Arc<Self>>,
        cause: OperationError,
    ) -> ConnectError {
        match diagnostic {
            Some(diagnostic) => diagnostic.operation(cause),
            None => ErrorCodes::of(cause),
        }
    }

    pub(crate) fn batch(self: &Arc<Self>, cause: RecomputeFailure) -> ConnectError {
        self.select(Cause::Batch(cause))
    }

    pub(crate) fn offer(self: &Arc<Self>, cause: RequestResponseError) -> ConnectError {
        self.select(Cause::Offer(cause))
    }

    pub(crate) fn cancel(self: &Arc<Self>) -> ConnectError {
        self.select(Cause::Canceled)
    }

    pub(super) fn for_error<'a>(
        error: &ConnectError,
        original: Option<&'a Arc<Self>>,
    ) -> Option<&'a Self> {
        if error.message.is_some() {
            return None;
        }
        let original = original?;
        let source = error.source_arc()?;
        let selected = source.downcast_ref::<Self>()?;
        std::ptr::eq(selected, original.as_ref()).then_some(original.as_ref())
    }

    /// Called after the attributed reply has been reserved and before the coordinator starts work.
    pub(crate) fn mark_admitted(&self) {
        self.admitted.store(true, Ordering::Release);
    }

    pub(super) fn is_admitted(&self) -> bool {
        self.admitted.load(Ordering::Acquire)
    }

    pub(super) fn offer_refusal(&self) -> Option<ResourceBoundError> {
        match self.cause.get()? {
            Cause::Offer(cause) => cause.terminal_limit(),
            _ => None,
        }
    }

    pub(super) fn is_cancellation(&self) -> bool {
        matches!(self.cause.get(), Some(Cause::Canceled))
    }

    pub(super) fn public_message(&self) -> Option<crate::errors::ErrorDiagnostic<'_>> {
        match self.cause.get()? {
            Cause::Operation(cause) => Some(ErrorCodes::public_diagnostic(cause)),
            Cause::Batch(cause) => Some(ErrorCodes::public_diagnostic(&cause.cause)),
            Cause::Canceled | Cause::Offer(_) => None,
        }
    }
}

impl fmt::Debug for RecomputeDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RecomputeDiagnostic")
            .field("source", &self.source())
            .finish_non_exhaustive()
    }
}

impl fmt::Display for RecomputeDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.source() {
            Some(cause) => fmt::Display::fmt(cause, formatter),
            None => formatter.write_str(crate::response::SERVER_CANCELLATION_MESSAGE),
        }
    }
}

impl Error for RecomputeDiagnostic {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.get()?.source()
    }
}

pub(super) struct DiagnosticResponse<'a> {
    pub(super) error: &'a ConnectError,
    pub(super) message: crate::errors::ErrorDiagnostic<'a>,
}

struct DisplayMessage<'a>(crate::errors::ErrorDiagnostic<'a>);

impl Serialize for DisplayMessage<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl Serialize for DiagnosticResponse<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let has_details = !self.error.details.is_empty();
        let mut response =
            serializer.serialize_struct("ConnectError", 2 + usize::from(has_details))?;
        response.serialize_field("code", &self.error.code)?;
        response.serialize_field("message", &DisplayMessage(self.message))?;
        if has_details {
            response.serialize_field("details", &self.error.details)?;
        }
        response.end()
    }
}
