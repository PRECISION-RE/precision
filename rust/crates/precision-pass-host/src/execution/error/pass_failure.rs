use thiserror::Error;

use super::pass_failure_kind::PassFailureKind;
use crate::identity::PassIdentity;
use crate::record::RecordError;

/// The failure of one pass run, carrying the identity of the pass that failed.
#[derive(Debug, Error)]
#[error("{identity} failed: {kind}{cleanup}", cleanup = .record_clear_failure.as_ref().map_or_default(|failure| format!("; crash-note cleanup failed: {failure}")))]
pub struct PassFailure {
    identity: PassIdentity,
    #[source]
    kind: PassFailureKind,
    record_clear_failure: Option<RecordError>,
}

#[bon::bon]
impl PassFailure {
    /// Primary run failure before optional crash-note cleanup diagnostics.
    #[builder]
    pub(in crate::execution) fn new(identity: PassIdentity, kind: PassFailureKind) -> Self {
        Self {
            identity,
            kind,
            record_clear_failure: None,
        }
    }

    pub(in crate::execution) fn with_record_clear_failure(mut self, failure: RecordError) -> Self {
        self.record_clear_failure = Some(failure);
        self
    }

    /// The pass that failed.
    #[must_use]
    pub const fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    /// How it failed.
    #[must_use]
    pub const fn kind(&self) -> &PassFailureKind {
        &self.kind
    }

    /// Independent failure to clear the crash note after the primary pass failure.
    #[must_use]
    pub const fn record_clear_failure(&self) -> Option<&RecordError> {
        self.record_clear_failure.as_ref()
    }
}
