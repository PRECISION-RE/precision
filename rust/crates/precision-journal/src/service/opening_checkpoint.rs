use std::{cell::Cell, convert::Infallible, fmt};

use precision_pass_host::{PassContext, PassStop};

use crate::{DerivedError, JournalError};

#[derive(Clone, Copy)]
pub(crate) enum CheckpointSource<'checkpoint> {
    Pass(&'checkpoint PassContext),
    Journal(&'checkpoint dyn Fn() -> Result<(), JournalError>),
    Infallible,
}

/// Checkpoint for an opening and its recovery, retaining the original stop type.
#[derive(Clone, Copy)]
pub struct OpeningCheckpoint<'checkpoint> {
    pub(crate) source: CheckpointSource<'checkpoint>,
    refused: Option<&'checkpoint Cell<bool>>,
}

impl fmt::Debug for OpeningCheckpoint<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let source = match self.source {
            CheckpointSource::Pass(_) => "pass",
            CheckpointSource::Journal(_) => "journal",
            CheckpointSource::Infallible => "infallible",
        };
        formatter
            .debug_struct("OpeningCheckpoint")
            .field("source", &source)
            .finish_non_exhaustive()
    }
}

impl<'checkpoint> OpeningCheckpoint<'checkpoint> {
    /// An existing checkpoint that can return any journal refusal.
    #[must_use]
    pub const fn journal(check: &'checkpoint dyn Fn() -> Result<(), JournalError>) -> Self {
        Self {
            source: CheckpointSource::Journal(check),
            refused: None,
        }
    }

    /// The original checkpoint of an opening pass.
    #[must_use]
    pub const fn pass(context: &'checkpoint PassContext) -> Self {
        Self {
            source: CheckpointSource::Pass(context),
            refused: None,
        }
    }

    /// Opening with no additional stop source. Projection checks still apply.
    #[must_use]
    pub const fn infallible() -> Self {
        Self {
            source: CheckpointSource::Infallible,
            refused: None,
        }
    }

    /// Runs the original checkpoint at a boundary returning a journal refusal.
    ///
    /// # Errors
    /// The original checkpoint refusal.
    pub fn check(&self) -> Result<(), JournalError> {
        match self.source {
            CheckpointSource::Pass(context) => {
                self.observe(context.checkpoint()).map_err(Into::into)
            }
            CheckpointSource::Journal(check) => self.observe(check()),
            CheckpointSource::Infallible => Ok(()),
        }
    }

    pub(crate) fn report_to<'flag>(
        &'flag self,
        refused: &'flag Cell<bool>,
    ) -> OpeningCheckpoint<'flag> {
        debug_assert!(self.refused.is_none());
        OpeningCheckpoint {
            source: self.source,
            refused: Some(refused),
        }
    }

    pub(crate) fn observe<C>(&self, result: Result<(), C>) -> Result<(), C> {
        if result.is_err()
            && let Some(refused) = self.refused
        {
            refused.set(true);
        }
        result
    }
}

impl From<PassStop> for JournalError {
    fn from(source: PassStop) -> Self {
        DerivedError::from(source).into()
    }
}

impl From<Infallible> for JournalError {
    fn from(source: Infallible) -> Self {
        match source {}
    }
}
